//! Command palette items and ranking.

use std::path::PathBuf;

use wisp_storage::collection::{CollectionTree, Node};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandId {
    Send,
    Save,
    NewRequest,
    CloseTab,
    OpenCollection,
    NewCollection,
    NewEnvironment,
    SwitchCollection,
    CloseCollection,
    SwitchEnvironment,
    ToggleTheme,
    ToggleLayout,
    ReloadFromDisk,
    Import,
    ShowHistory,
    ShowCookieJar,
    ClearHistory,
    ToggleHistoryBodies,
    ToggleSystemTrust,
    ChooseCaFile,
    ClearCaFile,
    ToggleConfirmSend,
    Variables,
    ShareSecrets,
    NewFolder,
    FormatBody,
    Explain,
    CopyResolvedUrl,
    CopyAsCurl,
    CopyAsCurlSecrets,
    DeleteRequest,
    SaveAndClose,
    ToggleSidebar,
    ThemeSystem,
    ThemeLight,
    ThemeDark,
    SecretsKeychain,
    SecretsFile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteKind {
    Request(PathBuf),
    Environment(Option<String>),
    /// An open collection, by root, so a list change cannot retarget it.
    Collection(PathBuf),
    Command(CommandId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteMode {
    All,
    Environments,
    Collections,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteItem {
    pub label: String,
    pub detail: String,
    pub kind: PaletteKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    pub index: usize,
    pub score: i64,
    pub positions: Vec<usize>,
}

impl CommandId {
    pub const ALL: [CommandId; 38] = [
        CommandId::Send,
        CommandId::Save,
        CommandId::NewRequest,
        CommandId::CloseTab,
        CommandId::OpenCollection,
        CommandId::NewCollection,
        CommandId::NewEnvironment,
        CommandId::SwitchCollection,
        CommandId::CloseCollection,
        CommandId::SwitchEnvironment,
        CommandId::ToggleTheme,
        CommandId::ToggleLayout,
        CommandId::ReloadFromDisk,
        CommandId::Import,
        CommandId::ShowHistory,
        CommandId::ShowCookieJar,
        CommandId::ClearHistory,
        CommandId::ToggleHistoryBodies,
        CommandId::ToggleSystemTrust,
        CommandId::ChooseCaFile,
        CommandId::ClearCaFile,
        CommandId::ToggleConfirmSend,
        CommandId::Variables,
        CommandId::ShareSecrets,
        CommandId::NewFolder,
        CommandId::FormatBody,
        CommandId::Explain,
        CommandId::CopyResolvedUrl,
        CommandId::CopyAsCurl,
        CommandId::CopyAsCurlSecrets,
        CommandId::DeleteRequest,
        CommandId::SaveAndClose,
        CommandId::ToggleSidebar,
        CommandId::ThemeSystem,
        CommandId::ThemeLight,
        CommandId::ThemeDark,
        CommandId::SecretsKeychain,
        CommandId::SecretsFile,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CommandId::Send => "Send request",
            CommandId::Save => "Save request",
            CommandId::NewRequest => "New request",
            CommandId::CloseTab => "Close tab",
            CommandId::OpenCollection => "Open collection",
            CommandId::NewCollection => "New collection…",
            CommandId::NewEnvironment => "New environment…",
            CommandId::SwitchCollection => "Switch collection…",
            CommandId::CloseCollection => "Close collection",
            CommandId::SwitchEnvironment => "Switch environment",
            CommandId::ToggleTheme => "Toggle theme",
            CommandId::ToggleLayout => "Toggle layout",
            CommandId::ReloadFromDisk => "Reload from disk",
            CommandId::Import => "Import...",
            CommandId::ShowHistory => "Show history",
            CommandId::ShowCookieJar => "Show cookies",
            CommandId::ClearHistory => "Clear history",
            CommandId::ToggleHistoryBodies => "Toggle storing response bodies in history",
            CommandId::ToggleSystemTrust => "Toggle system certificate trust",
            CommandId::ChooseCaFile => "Choose CA certificate file…",
            CommandId::ClearCaFile => "Clear CA certificate file",
            CommandId::ToggleConfirmSend => "Toggle confirm before send (this environment)",
            CommandId::Variables => "Variables…",
            CommandId::ShareSecrets => "Share keychain secrets with another folder…",
            CommandId::NewFolder => "New folder…",
            CommandId::FormatBody => "Format body",
            CommandId::Explain => "Explain request",
            CommandId::CopyResolvedUrl => "Copy resolved URL",
            CommandId::CopyAsCurl => "Copy as curl",
            CommandId::CopyAsCurlSecrets => "Copy as curl with secrets…",
            CommandId::DeleteRequest => "Delete request…",
            CommandId::SaveAndClose => "Save and close tab",
            CommandId::ToggleSidebar => "Show or hide sidebar",
            CommandId::ThemeSystem => "Theme: system",
            CommandId::ThemeLight => "Theme: light",
            CommandId::ThemeDark => "Theme: dark",
            CommandId::SecretsKeychain => "Secrets storage: keychain",
            CommandId::SecretsFile => "Secrets storage: file",
        }
    }
}

fn collect_requests(nodes: &[Node], out: &mut Vec<PaletteItem>) {
    for n in nodes {
        match n {
            Node::Folder { children, .. } => collect_requests(children, out),
            Node::Request(m) => out.push(PaletteItem {
                label: m.name.clone(),
                detail: m.path.display().to_string(),
                kind: PaletteKind::Request(m.path.clone()),
            }),
            Node::Invalid { .. } => {}
        }
    }
}

pub fn items(
    tree: Option<&CollectionTree>,
    environments: &[String],
    active_env: Option<&str>,
    mode: PaletteMode,
) -> Vec<PaletteItem> {
    let mut out = Vec::new();
    match mode {
        PaletteMode::All => {
            if let Some(t) = tree {
                collect_requests(&t.nodes, &mut out);
            }
            // An environment needs a collection to live in.
            out.extend(
                CommandId::ALL
                    .iter()
                    .filter(|c| tree.is_some() || **c != CommandId::NewEnvironment)
                    .map(|c| PaletteItem {
                        label: c.label().to_string(),
                        detail: String::new(),
                        kind: PaletteKind::Command(*c),
                    }),
            );
        }
        // Built by `collection_items`: the list is not part of the tree.
        PaletteMode::Collections => {}
        PaletteMode::Environments => {
            let mark = |on: bool| {
                if on {
                    "active".to_string()
                } else {
                    String::new()
                }
            };
            out.push(PaletteItem {
                label: "No environment".to_string(),
                detail: mark(active_env.is_none()),
                kind: PaletteKind::Environment(None),
            });
            out.extend(environments.iter().map(|e| PaletteItem {
                label: e.clone(),
                detail: mark(active_env == Some(e.as_str())),
                kind: PaletteKind::Environment(Some(e.clone())),
            }));
        }
    }
    out
}

/// Drop the commands that do not apply: sharing is offered only from a bound collection root.
pub fn retain_available(items: &mut Vec<PaletteItem>, can_share: bool) {
    items.retain(|i| can_share || i.kind != PaletteKind::Command(CommandId::ShareSecrets));
}

/// The open collections by name, the path as detail. `active` is marked in the detail.
pub fn collection_items(open: &[(String, PathBuf)], active: Option<usize>) -> Vec<PaletteItem> {
    open.iter()
        .enumerate()
        .map(|(i, (name, path))| PaletteItem {
            label: name.clone(),
            detail: if active == Some(i) {
                format!("{} (active)", path.display())
            } else {
                path.display().to_string()
            },
            kind: PaletteKind::Collection(path.clone()),
        })
        .collect()
}

/// Score `query` (lowercased chars) as a subsequence of `text`; returns the
/// best score and matched char indices.
fn score_text(text: &str, query: &[char]) -> Option<(i64, Vec<usize>)> {
    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = chars
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();
    let mut best: Option<(i64, Vec<usize>)> = None;
    for start in 0..lower.len() {
        if lower[start] != query[0] {
            continue;
        }
        let mut pos = vec![start];
        let mut at = start + 1;
        for q in &query[1..] {
            while at < lower.len() && lower[at] != *q {
                at += 1;
            }
            if at >= lower.len() {
                break;
            }
            pos.push(at);
            at += 1;
        }
        if pos.len() != query.len() {
            break; // later starts can only fail too
        }
        let mut score = 0i64;
        for (k, &p) in pos.iter().enumerate() {
            score += 10;
            let word_start = p == 0
                || !chars[p - 1].is_alphanumeric()
                || (chars[p - 1].is_lowercase() && chars[p].is_uppercase());
            if word_start {
                score += 10;
            }
            if k > 0 {
                let gap = (p - pos[k - 1] - 1) as i64;
                if gap == 0 {
                    score += 15;
                } else {
                    score -= gap.min(10);
                }
            }
        }
        score -= (start as i64).min(10);
        if start == 0 {
            score += 20;
            if pos.windows(2).all(|w| w[1] == w[0] + 1) {
                score += 30;
            }
        }
        if best.as_ref().is_none_or(|(b, _)| score > *b) {
            best = Some((score, pos));
        }
    }
    best
}

pub fn filter(items: &[PaletteItem], query: &str, limit: usize) -> Vec<Match> {
    let q: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(|c| c.to_lowercase())
        .collect();
    if q.is_empty() {
        return (0..items.len().min(limit))
            .map(|index| Match {
                index,
                score: 0,
                positions: Vec::new(),
            })
            .collect();
    }
    let mut out: Vec<Match> = items
        .iter()
        .enumerate()
        .filter_map(|(index, it)| {
            if let Some((score, positions)) = score_text(&it.label, &q) {
                Some(Match {
                    index,
                    score: score + 1000,
                    positions,
                })
            } else {
                score_text(&it.detail, &q).map(|(score, _)| Match {
                    index,
                    score,
                    positions: Vec::new(),
                })
            }
        })
        .collect();
    out.sort_by(|a, b| b.score.cmp(&a.score).then(a.index.cmp(&b.index)));
    out.truncate(limit);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use wisp_core::Method;
    use wisp_core::request::CollectionDefaults;
    use wisp_storage::collection::RequestMeta;

    fn item(label: &str, detail: &str) -> PaletteItem {
        PaletteItem {
            label: label.into(),
            detail: detail.into(),
            kind: PaletteKind::Command(CommandId::Send),
        }
    }

    #[test]
    fn keychain_share_command_is_absent_from_an_unbound_root() {
        let all = items(None, &[], None, PaletteMode::All);
        assert!(
            !all.iter()
                .any(|i| i.kind == PaletteKind::Command(CommandId::NewEnvironment))
        );
        assert!(
            all.iter()
                .any(|i| i.kind == PaletteKind::Command(CommandId::NewCollection))
        );
        let has = |v: &[PaletteItem]| {
            v.iter()
                .any(|i| i.kind == PaletteKind::Command(CommandId::ShareSecrets))
        };
        let mut hidden = all.clone();
        retain_available(&mut hidden, false);
        assert!(has(&all) && !has(&hidden));
        let mut shown = all.clone();
        retain_available(&mut shown, true);
        assert!(has(&shown));
        assert!(hidden.iter().any(|i| i.label == "Variables…"));
    }

    fn order(items: &[PaletteItem], q: &str) -> Vec<usize> {
        filter(items, q, 100).into_iter().map(|m| m.index).collect()
    }

    #[test]
    fn items_all_and_envs() {
        let meta = |n: &str, p: &str| {
            Node::Request(RequestMeta {
                path: p.into(),
                name: n.into(),
                method: Method::Get,
            })
        };
        let tree = CollectionTree {
            root: "/r".into(),
            defaults: CollectionDefaults::default(),
            folders: Default::default(),
            nodes: vec![
                Node::Folder {
                    path: "users".into(),
                    name: "users".into(),
                    children: vec![
                        meta("Get user", "users/get.toml"),
                        Node::Invalid {
                            path: "users/bad.toml".into(),
                            error: "x".into(),
                        },
                    ],
                },
                meta("Ping", "ping.toml"),
            ],
        };
        let all = items(Some(&tree), &[], None, PaletteMode::All);
        assert_eq!(all.len(), 2 + CommandId::ALL.len());
        assert_eq!(all[0].label, "Get user");
        assert_eq!(all[0].detail, "users/get.toml");
        assert_eq!(all[0].kind, PaletteKind::Request("users/get.toml".into()));
        assert_eq!(all[2].label, "Send request");
        assert_eq!(
            items(None, &[], None, PaletteMode::All).len(),
            CommandId::ALL.len() - 1
        );

        let envs = vec!["dev".to_string(), "prod".to_string()];
        let e = items(None, &envs, Some("prod"), PaletteMode::Environments);
        assert_eq!(e.len(), 3);
        assert_eq!(e[0].label, "No environment");
        assert_eq!(e[0].kind, PaletteKind::Environment(None));
        assert_eq!(e[0].detail, "");
        assert_eq!(e[2].detail, "active");
        assert_eq!(e[2].kind, PaletteKind::Environment(Some("prod".into())));
        let e = items(None, &envs, None, PaletteMode::Environments);
        assert_eq!(e[0].detail, "active");
    }

    #[test]
    fn collections_items_list_open_ones_by_name_with_the_path() {
        let open = vec![
            ("api".to_string(), PathBuf::from("/w/api")),
            ("web".to_string(), PathBuf::from("/w/web")),
        ];
        let v = collection_items(&open, Some(1));
        assert_eq!(v[0].label, "api");
        assert_eq!(v[0].detail, "/w/api");
        assert_eq!(v[0].kind, PaletteKind::Collection("/w/api".into()));
        assert_eq!(v[1].detail, "/w/web (active)");
    }

    #[test]
    fn empty_query_keeps_order_and_limit() {
        let v = vec![item("b", ""), item("a", ""), item("c", "")];
        assert_eq!(
            filter(&v, "", 2)
                .iter()
                .map(|m| m.index)
                .collect::<Vec<_>>(),
            vec![0, 1]
        );
    }

    #[test]
    fn ranking() {
        let v = vec![
            item("a long scattered thing", ""), // s..c..t scattered
            item("Send request", ""),
            item("Resend", ""),
            item("Save token", ""),
        ];
        // prefix first, then contiguous mid-word, then scattered
        assert_eq!(order(&v, "sen"), vec![1, 2, 3, 0]);
        // word-start beats mid-word
        let w = vec![item("xrequest", ""), item("Send request", "")];
        assert_eq!(order(&w, "req"), vec![1, 0]);
        // contiguous beats scattered
        let c = vec![item("s_e_n_d", ""), item("send", "")];
        assert_eq!(order(&c, "send"), vec![1, 0]);
    }

    #[test]
    fn ties_and_exclusion_and_positions() {
        let v = vec![item("abc", ""), item("abc", ""), item("xyz", "")];
        assert_eq!(order(&v, "ABC"), vec![0, 1]);
        let m = filter(&v, "ac", 10);
        assert_eq!(m[0].positions, vec![0, 2]);
        let d = vec![item("zzz", "users/get.toml")];
        let m = filter(&d, "ugt", 10);
        assert_eq!(m.len(), 1);
        assert!(m[0].positions.is_empty());
        let u = vec![item("Ünï", "")];
        assert_eq!(filter(&u, "nï", 5)[0].positions, vec![1, 2]);
    }
}
