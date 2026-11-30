use super::engine::lookup_all;
use super::*;
use crate::request::{Auth, Body, CollectionDefaults, Environment, FolderDefaults, Request, Var};

fn var(n: &str, v: &str) -> Var {
    Var {
        name: n.into(),
        value: v.into(),
    }
}

fn kv(n: &str, v: &str, enabled: bool) -> crate::request::KeyValue {
    crate::request::KeyValue {
        name: n.into(),
        value: v.into(),
        enabled,
    }
}

fn scope<'a>(
    c: &'a CollectionDefaults,
    f: &'a [FolderDefaults],
    e: Option<&'a Environment>,
) -> Scope<'a> {
    Scope {
        collection: c,
        folders: f.iter().collect(),
        environment: e,
    }
}

fn folder(vars: Vec<Var>) -> FolderDefaults {
    FolderDefaults {
        vars,
        ..Default::default()
    }
}

fn names(l: &VarListing) -> Vec<&str> {
    l.rows.iter().map(|r| r.name.as_str()).collect()
}

fn row<'a>(l: &'a VarListing, n: &str) -> &'a VarRow {
    l.rows.iter().find(|r| r.name == n).expect("row")
}

#[test]
fn first_use_order_across_fields() {
    let c = CollectionDefaults::default();
    let r = Request {
        url: "{{host}}/x/{id}".into(),
        path: vec![var("id", "{{pid}}")],
        params: vec![kv("q", "{{query}}", true), kv("off", "{{skipped}}", false)],
        headers: vec![kv("H", "{{hdr}}", true)],
        auth: Auth::Bearer {
            token: "{{tok}}".into(),
        },
        body: Body::Text(crate::request::TextBody {
            content: "{{b}}".into(),
            sidecar: None,
        }),
        ..Default::default()
    };
    let l = list_vars(&r, &scope(&c, &[], None));
    assert_eq!(
        names(&l),
        ["host", "pid", "query", "hdr", "tok", "b"].as_slice()
    );
}

#[test]
fn unused_names_follow_sorted_with_no_places() {
    let c = CollectionDefaults {
        vars: vec![var("zeta", "1"), var("alpha", "2")],
        ..Default::default()
    };
    let r = Request {
        url: "{{used}}".into(),
        vars: vec![var("used", "u"), var("mid", "m")],
        ..Default::default()
    };
    let l = list_vars(&r, &scope(&c, &[], None));
    assert_eq!(names(&l), ["used", "alpha", "mid", "zeta"].as_slice());
    assert!(row(&l, "alpha").used_at.is_empty());
    assert_eq!(row(&l, "used").used_at, vec![Location::Url]);
}

#[test]
fn used_name_without_value_has_no_winner() {
    let c = CollectionDefaults::default();
    let r = Request {
        url: "{{nope}}".into(),
        ..Default::default()
    };
    let l = list_vars(&r, &scope(&c, &[], None));
    assert!(row(&l, "nope").winner.is_none());
    assert!(row(&l, "nope").shadowed.is_empty());
}

#[test]
fn dynamic_names_are_not_rows() {
    let c = CollectionDefaults::default();
    let r = Request {
        url: "{{$uuid}}/{{$timestamp}}/{{$other}}".into(),
        ..Default::default()
    };
    assert!(list_vars(&r, &scope(&c, &[], None)).rows.is_empty());
}

#[test]
fn used_at_once_per_place() {
    let c = CollectionDefaults::default();
    let r = Request {
        url: "{{a}}{{a}}".into(),
        headers: vec![kv("H", "{{a}}", true)],
        ..Default::default()
    };
    let l = list_vars(&r, &scope(&c, &[], None));
    assert_eq!(
        row(&l, "a").used_at,
        vec![Location::Url, Location::Header("H".into())]
    );
}

#[test]
fn name_used_through_another_variable() {
    let c = CollectionDefaults::default();
    let r = Request {
        url: "{{a}}".into(),
        vars: vec![var("a", "{{b}}"), var("b", "end")],
        ..Default::default()
    };
    let l = list_vars(&r, &scope(&c, &[], None));
    assert_eq!(names(&l), ["a", "b"].as_slice());
    assert_eq!(row(&l, "b").used_at, vec![Location::Var("a".into())]);
    assert_eq!(
        row(&l, "a").winner.as_ref().unwrap().sent.as_deref(),
        Some("end")
    );
}

#[test]
fn cycle_yields_rows() {
    let c = CollectionDefaults::default();
    let r = Request {
        url: "{{a}}".into(),
        vars: vec![var("a", "{{b}}"), var("b", "{{a}}")],
        ..Default::default()
    };
    let l = list_vars(&r, &scope(&c, &[], None));
    assert_eq!(names(&l), ["a", "b"].as_slice());
    assert_eq!(row(&l, "a").winner.as_ref().unwrap().sent, None);
}

#[test]
fn agrees_with_lookup_over_layer_subsets() {
    for mask in 0u8..64 {
        let on = |b: u8| mask & (1 << b) != 0;
        let c = CollectionDefaults {
            vars: if on(0) { vec![var("k", "col")] } else { vec![] },
            ..Default::default()
        };
        let f = [
            folder(if on(1) {
                vec![var("k", "outer")]
            } else {
                vec![]
            }),
            folder(if on(2) {
                vec![var("k", "inner")]
            } else {
                vec![]
            }),
        ];
        let env = Environment {
            name: "e".into(),
            vars: if on(3) { vec![var("k", "env")] } else { vec![] },
            secrets: if on(4) { vec![var("k", "sec")] } else { vec![] },
        };
        let r = Request {
            url: "{{k}}".into(),
            vars: if on(5) { vec![var("k", "req")] } else { vec![] },
            ..Default::default()
        };
        let s = scope(&c, &f, Some(&env));
        let l = list_vars(&r, &s);
        let all = lookup_all(&r, &s, "k");
        let rw = row(&l, "k");
        match lookup_var(&r, &s, "k") {
            VarLookup::Found { source, value, .. } => {
                let w = rw.winner.as_ref().unwrap();
                assert_eq!(w.source, source);
                assert_eq!(w.sent.as_deref(), Some(value.as_str()));
                let rest: Vec<_> = all.iter().skip(1).map(|(_, s)| s.clone()).collect();
                let got: Vec<_> = rw.shadowed.iter().map(|e| e.source.clone()).collect();
                assert_eq!(got, rest, "mask {mask}");
            }
            _ => assert!(rw.winner.is_none() && all.is_empty(), "mask {mask}"),
        }
    }
}

#[test]
fn all_five_layers_in_order() {
    let c = CollectionDefaults {
        vars: vec![var("k", "col")],
        ..Default::default()
    };
    let f = [
        folder(vec![var("k", "outer")]),
        folder(vec![var("k", "inner")]),
    ];
    let env = Environment {
        name: "e".into(),
        vars: vec![var("k", "env")],
        secrets: vec![var("k", "sec")],
    };
    let r = Request {
        url: "{{k}}".into(),
        vars: vec![var("k", "req")],
        ..Default::default()
    };
    let l = list_vars(&r, &scope(&c, &f, Some(&env)));
    let k = row(&l, "k");
    assert_eq!(k.winner.as_ref().unwrap().source, VarSource::Request);
    let order: Vec<_> = k.shadowed.iter().map(|e| e.source.clone()).collect();
    assert_eq!(
        order,
        vec![
            VarSource::Folder(1),
            VarSource::Folder(0),
            VarSource::Secret,
            VarSource::Environment,
            VarSource::Collection
        ]
    );
    assert!(k.shadowed.iter().all(|e| e.sent.is_none()));
}

#[test]
fn secret_beats_environment_variable() {
    let c = CollectionDefaults::default();
    let env = Environment {
        name: "e".into(),
        vars: vec![var("k", "plain")],
        secrets: vec![var("k", "hush")],
    };
    let r = Request {
        url: "{{k}}".into(),
        ..Default::default()
    };
    let l = list_vars(&r, &scope(&c, &[], Some(&env)));
    let k = row(&l, "k");
    let w = k.winner.as_ref().unwrap();
    assert_eq!(w.source, VarSource::Secret);
    assert!(w.secret);
    assert_eq!(k.shadowed.len(), 1);
    assert_eq!(k.shadowed[0].source, VarSource::Environment);
    assert!(!k.shadowed[0].secret);
}

#[test]
fn collection_default_is_shadowed_by_environment() {
    let c = CollectionDefaults {
        vars: vec![var("k", "col")],
        ..Default::default()
    };
    let env = Environment {
        name: "e".into(),
        vars: vec![var("k", "env")],
        secrets: vec![],
    };
    let r = Request {
        url: "{{k}}".into(),
        ..Default::default()
    };
    let l = list_vars(&r, &scope(&c, &[], Some(&env)));
    let k = row(&l, "k");
    assert_eq!(k.winner.as_ref().unwrap().source, VarSource::Environment);
    assert_eq!(k.shadowed[0].source, VarSource::Collection);
}

#[test]
fn winner_secret_taint_through_expansion() {
    let c = CollectionDefaults::default();
    let env = Environment {
        name: "e".into(),
        vars: vec![var("a", "x{{s}}")],
        secrets: vec![var("s", "hush")],
    };
    let r = Request {
        url: "{{a}}".into(),
        ..Default::default()
    };
    let l = list_vars(&r, &scope(&c, &[], Some(&env)));
    let w = row(&l, "a").winner.as_ref().unwrap();
    assert!(w.secret);
    assert_eq!(w.raw, "x{{s}}");
    assert_eq!(w.sent.as_deref(), Some("xhush"));
}

#[test]
fn inherited_headers_and_auth_count_as_uses() {
    let c = CollectionDefaults {
        headers: vec![kv("X", "{{ch}}", true)],
        auth: Auth::Bearer {
            token: "{{ct}}".into(),
        },
        ..Default::default()
    };
    let r = Request::default();
    let l = list_vars(&r, &scope(&c, &[], None));
    assert_eq!(names(&l), ["ch", "ct"].as_slice());
    assert_eq!(row(&l, "ct").used_at, vec![Location::Auth]);
}

#[test]
fn debug_redacts_var_entry() {
    let e = VarEntry {
        source: VarSource::Secret,
        raw: "hunter2-raw".into(),
        sent: Some("hunter2-sent".into()),
        secret: true,
    };
    let r = VarRow {
        name: "k".into(),
        used_at: vec![],
        winner: Some(e.clone()),
        shadowed: vec![e.clone()],
    };
    for s in [
        format!("{e:?}"),
        format!("{e:#?}"),
        format!("{r:?}"),
        format!("{r:#?}"),
    ] {
        assert!(!s.contains("hunter2"), "{s}");
        assert!(s.contains("<redacted>"));
    }
}
