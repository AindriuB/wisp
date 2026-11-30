//! Renders a [`PreparedRequest`] as a POSIX-shell `curl` command.
//!
//! Secrets are masked unless the caller asks to reveal them.

use crate::auth::EngineAuth;
use crate::redact::is_credential_name;
use crate::{Method, PreparedBody, PreparedPartValue, PreparedRequest};

const REDACTED: &str = "<redacted>";
const SECRET: &str = "<secret>";

/// Same set as resolve's encoder: everything but RFC 3986 unreserved characters.
const ENCODE: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

fn encode(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, ENCODE).to_string()
}

/// Renders `req` as one curl command. With `reveal == false`, every value in `secrets`
/// becomes `<secret>` and credential-bearing fields become `<redacted>`.
pub fn to_curl(req: &PreparedRequest, secrets: &[&str], reveal: bool) -> String {
    // Resolve percent-encodes path, query and form values, JSON-escapes GraphQL bodies and
    // base64s Basic auth (inside a redacted header), so mask every form it can emit.
    let mut owned: Vec<String> = Vec::new();
    for s in secrets.iter().filter(|s| !s.is_empty()) {
        let enc = encode(s);
        let form = enc.replace("%20", "+");
        // Catch-all path params are encoded one `/`-separated segment at a time.
        let segs = s.split('/').map(encode).collect::<Vec<_>>().join("/");
        // GraphQL bodies are serialised as JSON: string contents without the quotes.
        let json = serde_json::to_string(s).unwrap_or_default();
        let json = json.trim_matches('"').to_string();
        for v in [s.to_string(), enc, form, segs, json] {
            if !owned.contains(&v) {
                owned.push(v);
            }
        }
    }
    let mut sorted: Vec<&str> = owned.iter().map(String::as_str).collect();
    sorted.sort_by_key(|s| std::cmp::Reverse(s.len()));
    let mask = |text: &str| -> String {
        if reveal {
            text.to_string()
        } else {
            mask_secrets(text, &sorted)
        }
    };
    let cred = |text: &str| -> String {
        if reveal {
            text.to_string()
        } else {
            REDACTED.to_string()
        }
    };

    let mut preamble = String::new();
    let mut args: Vec<String> = Vec::new();

    let has_body = !matches!(req.body, PreparedBody::None);
    if req.method == Method::Head {
        args.push("--head".to_string());
    } else if !(req.method == Method::Get && !has_body) {
        args.push(format!("-X {}", method_name(&req.method)));
    }
    let url = if reveal {
        req.url.clone()
    } else {
        redact_url(&req.url)
    };
    args.push(format!("--url {}", quote(&mask(&url))));

    for h in &req.headers {
        let value = if !reveal && is_secret_header(&h.name) {
            cred(&h.value)
        } else {
            mask(&h.value)
        };
        args.push(format!(
            "-H {}",
            quote(&format!("{}: {}", mask(&h.name), value))
        ));
    }

    match &req.auth {
        Some(EngineAuth::Digest { username, password }) => {
            args.push("--digest".to_string());
            args.push(format!(
                "--user {}",
                quote(&format!("{}:{}", mask(username), cred(password)))
            ));
        }
        Some(EngineAuth::AwsSigV4 {
            access_key,
            secret_key,
            session_token,
            region,
            service,
        }) => {
            args.push(format!(
                "--aws-sigv4 {}",
                quote(&format!("aws:amz:{}:{}", mask(region), mask(service)))
            ));
            args.push(format!(
                "--user {}",
                quote(&format!("{}:{}", mask(access_key), cred(secret_key)))
            ));
            if !session_token.is_empty() {
                args.push(format!(
                    "-H {}",
                    quote(&format!("x-amz-security-token: {}", cred(session_token)))
                ));
            }
        }
        _ => {}
    }

    match &req.body {
        PreparedBody::None => {}
        PreparedBody::Bytes(bytes) => match std::str::from_utf8(bytes) {
            Ok(text) => args.push(format!("--data-raw {}", quote(&mask(text)))),
            Err(_) => preamble.push_str(&format!(
                "# body: {} bytes of binary data omitted\n",
                bytes.len()
            )),
        },
        PreparedBody::File(path) => args.push(format!(
            "--data-binary @{}",
            quote(&mask(&path.to_string_lossy()))
        )),
        PreparedBody::Multipart(parts) => {
            for part in parts {
                match &part.value {
                    PreparedPartValue::Text(t) => args.push(format!(
                        "--form-string {}",
                        quote(&format!("{}={}", mask(&part.name), mask(t)))
                    )),
                    PreparedPartValue::File(p) => args.push(format!(
                        "-F {}",
                        quote(&format!(
                            "{}=@{}",
                            mask(&part.name),
                            mask(&p.to_string_lossy())
                        ))
                    )),
                }
            }
        }
    }

    if let Some(t) = req.timeout {
        args.push(format!("--max-time {}", t.as_secs_f64()));
    }

    let mut out = preamble;
    out.push_str("curl");
    for a in args {
        out.push_str(" \\\n  ");
        out.push_str(&a);
    }
    out
}

fn method_name(m: &Method) -> &'static str {
    match m {
        Method::Get => "GET",
        Method::Post => "POST",
        Method::Put => "PUT",
        Method::Patch => "PATCH",
        Method::Delete => "DELETE",
        Method::Head => "HEAD",
        Method::Options => "OPTIONS",
    }
}

fn is_secret_header(name: &str) -> bool {
    let n = name.trim();
    is_credential_name(n)
        || ["authorization", "proxy-authorization", "cookie"]
            .iter()
            .any(|k| n.eq_ignore_ascii_case(k))
}

/// Single-quotes `s` for a POSIX shell.
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Replaces userinfo and credential-named query values with `<redacted>`.
fn redact_url(url: &str) -> String {
    let (before_frag, frag) = match url.find('#') {
        Some(i) => (&url[..i], &url[i..]),
        None => (url, ""),
    };
    let (base, query) = match before_frag.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (before_frag, None),
    };
    let (scheme, rest) = match base.split_once("://") {
        Some((s, r)) => (format!("{s}://"), r),
        None => (String::new(), base),
    };
    let auth_end = rest.find('/').unwrap_or(rest.len());
    let rest = match rest[..auth_end].rfind('@') {
        Some(at) => format!("{REDACTED}@{}", &rest[at + 1..]),
        None => rest.to_string(),
    };
    let mut out = format!("{scheme}{rest}");
    if let Some(q) = query {
        let pairs: Vec<String> = q
            .split('&')
            .map(|pair| match pair.split_once('=') {
                Some((k, _)) if is_credential_name(&percent_decode(k)) => {
                    format!("{k}={REDACTED}")
                }
                _ => pair.to_string(),
            })
            .collect();
        out.push('?');
        out.push_str(&pairs.join("&"));
    }
    out.push_str(frag);
    out
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Single pass: at each position the longest matching secret becomes `<secret>`.
/// `secrets` is sorted longest first and holds no empty string.
fn mask_secrets(text: &str, secrets: &[&str]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if let Some(s) = secrets.iter().find(|s| text[i..].starts_with(**s)) {
            out.push_str(SECRET);
            i += s.len();
        } else {
            // i < text.len() and advances by whole secrets or chars: always a char boundary.
            let ch = text[i..].chars().next().expect("in bounds");
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClientSettings, Header};
    use std::path::PathBuf;
    use std::time::Duration;

    fn base() -> PreparedRequest {
        PreparedRequest {
            method: Method::Get,
            url: "https://example.com/a".into(),
            headers: vec![],
            body: PreparedBody::None,
            timeout: None,
            client: ClientSettings {
                verify_tls: true,
                follow_redirects: true,
                proxy: None,
                collection: None,
            },
            warnings: vec![],
            auth: None,
            environment: None,
        }
    }

    fn hdr(n: &str, v: &str) -> Header {
        Header {
            name: n.into(),
            value: v.into(),
        }
    }

    /// Minimal POSIX word splitter: handles `\`-newline, single and double quotes, `\`.
    fn split(s: &str) -> Vec<String> {
        let mut words = vec![];
        let mut cur = String::new();
        let mut in_word = false;
        let mut it = s.chars().peekable();
        while let Some(c) = it.next() {
            match c {
                '\\' => match it.next() {
                    Some('\n') | None => {}
                    Some(n) => {
                        cur.push(n);
                        in_word = true;
                    }
                },
                '\'' => {
                    in_word = true;
                    for n in it.by_ref() {
                        if n == '\'' {
                            break;
                        }
                        cur.push(n);
                    }
                }
                '"' => {
                    in_word = true;
                    while let Some(n) = it.next() {
                        match n {
                            '"' => break,
                            '\\' => cur.push(it.next().unwrap()),
                            _ => cur.push(n),
                        }
                    }
                }
                c if c.is_whitespace() => {
                    if in_word {
                        words.push(std::mem::take(&mut cur));
                        in_word = false;
                    }
                }
                c => {
                    cur.push(c);
                    in_word = true;
                }
            }
        }
        if in_word {
            words.push(cur);
        }
        words
    }

    #[test]
    fn simple_get_has_no_method_flag() {
        let out = to_curl(&base(), &[], false);
        assert_eq!(out, "curl \\\n  --url 'https://example.com/a'");
    }

    #[test]
    fn post_emits_method_and_headers_in_order() {
        let mut r = base();
        r.method = Method::Post;
        r.headers = vec![hdr("Accept", "a/b"), hdr("X-One", "1")];
        let out = to_curl(&r, &[], false);
        let w = split(&out);
        assert_eq!(
            w,
            [
                "curl",
                "-X",
                "POST",
                "--url",
                "https://example.com/a",
                "-H",
                "Accept: a/b",
                "-H",
                "X-One: 1"
            ]
        );
    }

    #[test]
    fn get_with_body_keeps_method() {
        let mut r = base();
        r.body = PreparedBody::Bytes(b"x".to_vec());
        assert!(to_curl(&r, &[], false).contains("-X GET"));
    }

    #[test]
    fn utf8_body_is_kept_and_timeout_is_rendered() {
        let mut r = base();
        r.method = Method::Put;
        r.body = PreparedBody::Bytes(b"{\"a\":1}".to_vec());
        r.timeout = Some(Duration::from_secs(30));
        let w = split(&to_curl(&r, &[], false));
        assert!(w.windows(2).any(|p| p == ["--data-raw", "{\"a\":1}"]));
        assert!(w.windows(2).any(|p| p == ["--max-time", "30"]));
    }

    #[test]
    fn binary_body_omitted_with_comment() {
        let mut r = base();
        r.method = Method::Post;
        r.body = PreparedBody::Bytes(vec![0xff, 0xfe, 0x00]);
        let out = to_curl(&r, &[], false);
        assert!(out.starts_with("# body: 3 bytes of binary data omitted\ncurl"));
        assert!(!out.contains("--data-binary"));
    }

    #[test]
    fn file_body_renders_as_data_binary_at_path() {
        let mut r = base();
        r.method = Method::Post;
        r.body = PreparedBody::File(PathBuf::from("/tmp/a b.bin"));
        let out = to_curl(&r, &[], false);
        assert!(out.contains("--data-binary @'/tmp/a b.bin'"));
        let w = split(&out);
        assert!(w.contains(&"@/tmp/a b.bin".to_string()));
    }

    #[test]
    fn at_prefixed_text_renders_literally() {
        let mut r = base();
        r.method = Method::Post;
        r.body = PreparedBody::Bytes(b"@/etc/passwd".to_vec());
        let w = split(&to_curl(&r, &[], false));
        assert!(w.windows(2).any(|p| p == ["--data-raw", "@/etc/passwd"]));
        r.body = PreparedBody::Multipart(vec![crate::PreparedPart {
            name: "t".into(),
            value: PreparedPartValue::Text("@/etc/passwd".into()),
        }]);
        let w = split(&to_curl(&r, &[], false));
        assert!(
            w.windows(2)
                .any(|p| p == ["--form-string", "t=@/etc/passwd"])
        );
    }

    #[test]
    fn head_renders_head_flag_without_method() {
        let mut r = base();
        r.method = Method::Head;
        let out = to_curl(&r, &[], false);
        let w = split(&out);
        assert!(w.contains(&"--head".to_string()));
        assert!(!w.contains(&"-X".to_string()));
    }

    #[test]
    fn multipart_parts_render_as_form_flags() {
        let mut r = base();
        r.method = Method::Post;
        r.body = PreparedBody::Multipart(vec![
            crate::PreparedPart {
                name: "t".into(),
                value: PreparedPartValue::Text("hi".into()),
            },
            crate::PreparedPart {
                name: "f".into(),
                value: PreparedPartValue::File("/x/y".into()),
            },
        ]);
        let w = split(&to_curl(&r, &[], false));
        assert!(w.windows(2).any(|p| p == ["--form-string", "t=hi"]));
        assert!(w.windows(2).any(|p| p == ["-F", "f=@/x/y"]));
    }

    #[test]
    fn digest_and_sigv4_reveal_their_secrets_when_asked() {
        let mut r = base();
        r.auth = Some(EngineAuth::Digest {
            username: "u".into(),
            password: "pw".into(),
        });
        let w = split(&to_curl(&r, &[], true));
        assert!(w.contains(&"--digest".to_string()));
        assert!(w.windows(2).any(|p| p == ["--user", "u:pw"]));
        r.auth = Some(EngineAuth::AwsSigV4 {
            access_key: "AK".into(),
            secret_key: "SK".into(),
            session_token: "TOK".into(),
            region: "eu-west-1".into(),
            service: "s3".into(),
        });
        let w = split(&to_curl(&r, &[], true));
        assert!(
            w.windows(2)
                .any(|p| p == ["--aws-sigv4", "aws:amz:eu-west-1:s3"])
        );
        assert!(w.windows(2).any(|p| p == ["--user", "AK:SK"]));
        assert!(
            w.windows(2)
                .any(|p| p == ["-H", "x-amz-security-token: TOK"])
        );
    }

    #[test]
    fn sigv4_without_token_has_no_token_header() {
        let mut r = base();
        r.auth = Some(EngineAuth::AwsSigV4 {
            access_key: "AK".into(),
            secret_key: "SK".into(),
            session_token: String::new(),
            region: "r".into(),
            service: "s".into(),
        });
        assert!(!to_curl(&r, &[], true).contains("x-amz-security-token"));
    }

    #[test]
    fn masks_known_secret_everywhere() {
        const S: &str = "KNOWN-S3CRET-VALUE";
        let mut r = base();
        r.method = Method::Post;
        r.url = format!("https://example.com/p/{S}/x?q={S}&other=1");
        r.headers = vec![hdr("X-Custom", S)];
        r.body = PreparedBody::Bytes(format!("body {S}").into_bytes());
        r.auth = Some(EngineAuth::Digest {
            username: "u".into(),
            password: S.into(),
        });
        let out = to_curl(&r, &[S], false);
        assert!(!out.contains(S), "{out}");
        assert!(out.contains("<secret>"));

        r.body = PreparedBody::Multipart(vec![crate::PreparedPart {
            name: "t".into(),
            value: PreparedPartValue::Text(S.into()),
        }]);
        assert!(!to_curl(&r, &[S], false).contains(S));

        r.auth = Some(EngineAuth::AwsSigV4 {
            access_key: "AK".into(),
            secret_key: S.into(),
            session_token: S.into(),
            region: "r".into(),
            service: "s".into(),
        });
        assert!(!to_curl(&r, &[S], false).contains(S));
        // With no listed secrets, auth secrets are still redacted.
        let mut bare = base();
        bare.auth = r.auth.clone();
        assert!(!to_curl(&bare, &[], false).contains(S));
    }

    #[test]
    fn redacts_credential_sources_without_secret_list() {
        let mut r = base();
        r.url = "https://bob:hunter2@example.com/a?api_key=K1&page=2#f".into();
        r.headers = vec![
            hdr("Authorization", "Bearer T1"),
            hdr("proxy-authorization", "P1"),
            hdr("Cookie", "sid=C1"),
            hdr("X-Api-Key", "K2"),
            hdr("Accept", "ok"),
        ];
        let out = to_curl(&r, &[], false);
        for leak in ["hunter2", "bob", "K1", "T1", "P1", "C1", "K2"] {
            assert!(!out.contains(leak), "{leak} leaked: {out}");
        }
        assert!(out.contains("https://<redacted>@example.com/a?api_key=<redacted>&page=2#f"));
        assert!(out.contains("Accept: ok"));
        assert!(out.contains("Authorization: <redacted>"));
    }

    #[test]
    fn reveal_round_trips_hostile_value() {
        let nasty = "it's \"q\" $HOME a b\nline2";
        let mut r = base();
        r.method = Method::Post;
        r.headers = vec![hdr("X-Val", nasty), hdr("Authorization", "Bearer real")];
        r.body = PreparedBody::Bytes(nasty.as_bytes().to_vec());
        let w = split(&to_curl(&r, &[], true));
        assert!(
            w.windows(2)
                .any(|p| p == ["-H", &format!("X-Val: {nasty}")])
        );
        assert!(w.windows(2).any(|p| p == ["--data-raw", nasty]));
        assert!(
            w.windows(2)
                .any(|p| p == ["-H", "Authorization: Bearer real"])
        );
    }

    #[test]
    fn masking_handles_empty_overlapping_and_substring_secrets() {
        let mut r = base();
        r.headers = vec![hdr("X-A", "abcdef abc ab")];
        let out = to_curl(&r, &["", "ab", "abc", "abcdef", "bcd"], false);
        assert!(out.contains("X-A: <secret> <secret> <secret>"), "{out}");
        assert_eq!(mask_secrets("xx", &[]), "xx");
        // A secret that matches the placeholder text must not corrupt it.
        assert_eq!(mask_secrets("a", &["a", "secret"]), "<secret>");
    }

    #[test]
    fn masking_is_utf8_safe() {
        assert_eq!(mask_secrets("héllo wörld", &["wörld"]), "héllo <secret>");
    }

    #[test]
    fn masks_percent_and_form_encoded_secrets() {
        const S: &str = "p@ss word";
        let mut r = base();
        r.method = Method::Post;
        r.url = "https://example.com/p%40ss%20word/x?q=p%40ss%20word".into();
        r.body = PreparedBody::Bytes(b"f=p%40ss+word&g=p%40ss%20word".to_vec());
        let out = to_curl(&r, &[S], false);
        for leak in ["p%40ss", "p@ss", "word"] {
            assert!(!out.contains(leak), "{leak}: {out}");
        }
        assert_eq!(out.matches("<secret>").count(), 4, "{out}");
    }

    #[test]
    fn masks_json_escaped_graphql_secret() {
        const S: &str = "pa\"ss\\1";
        let mut r = base();
        r.method = Method::Post;
        let body = serde_json::json!({ "query": format!("{{ login(pw: \"{S}\") }}") }).to_string();
        assert!(body.contains("pa\\\"ss\\\\1"), "{body}");
        r.body = PreparedBody::Bytes(body.into_bytes());
        let out = to_curl(&r, &[S], false);
        assert!(!out.contains("pa\\\"ss"), "{out}");
        assert!(!out.contains("ss\\\\1"), "{out}");
        assert!(out.contains("<secret>"), "{out}");
    }

    #[test]
    fn masks_per_segment_encoded_catch_all_secret() {
        const S: &str = "ab+/cd=";
        let mut r = base();
        r.url = "https://example.com/f/ab%2B/cd%3D/x".into();
        let out = to_curl(&r, &[S], false);
        assert!(!out.contains("ab%2B"), "{out}");
        assert!(!out.contains("cd%3D"), "{out}");
        assert!(out.contains("/f/<secret>/x"), "{out}");
    }
}
