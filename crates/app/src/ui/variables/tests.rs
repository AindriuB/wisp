//! The Variables view over a real collection on disk, a `MemoryStore` and a temp data dir. The
//! OS keychain and the user's settings are never touched.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{Entity, TestAppContext, VisualTestContext};
use wisp_core::request::Var;
use wisp_storage::collection::CollectionId;
use wisp_storage::data_dir::DataDir;
use wisp_storage::vault::{MemoryStore, SecretStore, SecretValue, bind, secret_account};

use super::model::{Backend, Edit, Place, RULE_LINE, SHARED_SECRET_NOTE, run_edits};
use super::*;
use crate::settings::Settings;
use crate::tab::RequestTab;
use crate::ui::root::WorkspaceView;
use crate::vault::SharedStores;

const ID: &str = "abcdef0123456789";
/// The keychain secret's value. It must never appear in row text, a file or a log.
const SENTINEL: &str = "SENTINEL-s3cret-7f3a";
/// A secret typed in the view.
const TYPED: &str = "TYPED-s3cret-91bc";

struct Fx {
    _dir: tempfile::TempDir,
    root: PathBuf,
    store: Arc<MemoryStore>,
    ws: Entity<Workspace>,
    tab: Entity<RequestTab>,
}

fn write(path: PathBuf, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A bound collection: keychain-mode `dev` (secret `token`), file-mode `file` (secret `fkey`),
/// folder `api` and a request `api/r` using host, token, region and a missing name.
fn fixture(cx: &mut TestAppContext, env: &str) -> Fx {
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let data = DataDir::at(dir.path().join("data"));
    let root = dir.path().join("coll");
    write(
        root.join("collection.toml"),
        &format!(
            "format = 1\nid = \"{ID}\"\n[vars]\nhost = \"coll-host\"\nspare = \"x\"\napi_token = \"coll-tok\"\n"
        ),
    );
    write(
        root.join("api/folder.toml"),
        "[vars]\nhost = \"folder-host\"\n",
    );
    write(
        root.join("environments/dev.toml"),
        "secrets = \"keychain\"\nsecret_names = [\"token\", \"ghost\"]\n[vars]\nhost = \"env-host\"\nplain = \"p\"\n",
    );
    write(
        root.join("environments/file.toml"),
        "[vars]\nhost = \"f\"\n",
    );
    write(
        root.join("environments/file.secrets.toml"),
        &format!("[vars]\nfkey = \"{SENTINEL}\"\n"),
    );
    let root = root.canonicalize().unwrap();
    let id = CollectionId::parse(ID).unwrap();
    bind(&data, &id, &root).unwrap();
    let store = Arc::new(MemoryStore::new());
    store
        .set(
            &secret_account(&id, "dev", "token"),
            &SecretValue::new(SENTINEL),
        )
        .unwrap();
    let shared: SharedStores = store.clone();
    let ws = cx.new(|cx| {
        Workspace::with_data_dir(Settings::default(), None, None, shared, Some(data), cx)
    });
    let r = root.clone();
    ws.update(cx, |w, cx| w.open_collection(&r, cx).unwrap());
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.set_environment(Some(env), cx).unwrap());
    cx.run_until_parked();
    let rel = wisp_storage::ops::create_request(&root, Path::new("api"), "r").unwrap();
    ws.update(cx, |w, cx| {
        w.reload_tree(cx);
        w.open_request(&rel, cx)
    });
    let tab = ws.read_with(cx, |w, _| w.active_tab().unwrap());
    tab.update(cx, |t, cx| {
        t.edit(
            |d| {
                d.url =
                    "{{host}}/{{token}}/{{fkey}}/{{nope}}/{{region}}/{{ghost}}/{{greet}}/{{api_token}}"
                        .into();
                let var = |n: &str, v: &str| Var {
                    name: n.into(),
                    value: v.into(),
                };
                d.vars = vec![
                    var("region", "eu"),
                    var("greet", "Hi {{token}}"),
                    var("api_token", "abc123"),
                ];
            },
            cx,
        )
    });
    Fx {
        _dir: dir,
        root,
        store,
        ws,
        tab,
    }
}

fn view(fx: &Fx, cx: &mut TestAppContext) -> (Entity<VariablesView>, VisualTestContext) {
    let (ws, tab) = (fx.ws.clone(), fx.tab.clone());
    let (v, vcx) =
        cx.add_window_view(|window, cx| VariablesView::new(ws, Some(tab), None, window, cx));
    (v, vcx.clone())
}

fn edit(name: &str, value: &str, secret: bool, place: Place) -> Edit {
    Edit {
        name: name.into(),
        value: SecretValue::new(value),
        secret,
        place,
        delete: false,
        rename_from: None,
    }
}

fn save(v: &Entity<VariablesView>, edits: Vec<Edit>, cx: &mut VisualTestContext) {
    v.update(cx, |v, cx| {
        v.hold(edits, cx);
        v.save(cx);
    });
    cx.run_until_parked();
}

/// Every file under `root`, as text, except the file-mode secrets files.
fn collection_text(root: &Path) -> String {
    let mut out = String::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else if !p.to_string_lossy().ends_with(".secrets.toml") {
                out.push_str(&std::fs::read_to_string(&p).unwrap_or_default());
            }
        }
    }
    out
}

fn stored(fx: &Fx, env: &str, name: &str) -> Option<String> {
    let id = CollectionId::parse(ID).unwrap();
    fx.store
        .get(&secret_account(&id, env, name))
        .ok()
        .flatten()
        .map(|v| v.expose().to_string())
}

#[gpui::test]
fn the_view_opens_on_the_request_and_shows_its_rows(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let ws = fx.ws.clone();
    let (root_view, cx) = cx.add_window_view(|window, cx| WorkspaceView::new(ws, window, cx));
    root_view.update_in(cx, |r, window, cx| {
        r.open_variables(Some("host".into()), window, cx)
    });
    cx.run_until_parked();
    let v = root_view
        .read_with(cx, |r, _| r.variables_view())
        .expect("view open");
    let (used, _) = v.read_with(cx, |v, cx| v.rows(cx));
    let host = used.iter().find(|r| r.name == "host").expect("host row");
    assert_eq!(host.value, "folder-host");
    assert_eq!(host.chip, "api");
    let title = v.read_with(cx, |v, cx| super::title(&v.snapshot(cx).title));
    assert!(title.starts_with("Variables — "), "{title}");
    assert!(
        v.read_with(cx, |v, _| v.editor.is_some()),
        "host is preselected"
    );
    v.update_in(cx, |v, window, cx| v.close(window, cx));
    cx.run_until_parked();
    assert!(root_view.read_with(cx, |r, _| r.variables_view().is_none()));
}

#[gpui::test]
fn rows_carry_chips_missing_and_unused(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    let (used, unused) = v.read_with(cx, |v, cx| v.rows(cx));
    let get = |n: &str| used.iter().find(|r| r.name == n).unwrap().clone();
    assert!(get("nope").missing);
    assert_eq!(get("region").chip, "request");
    let token = get("token");
    assert!(token.secret);
    assert_eq!(token.store, Some("Keychain"));
    assert!(unused.iter().any(|r| r.name == "spare"));
    assert!(unused.iter().any(|r| r.name == "plain"));
    assert_eq!(
        RULE_LINE,
        "The closest value wins: request › folder › environment › collection"
    );
}

#[gpui::test]
fn the_secret_is_absent_from_rows_expanded_rows_and_show_everything(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    // The secret really is loaded, so its absence below means something.
    let loaded = fx.ws.read_with(cx, |w, _| {
        w.active_collection()
            .and_then(|c| c.active_env.as_ref())
            .is_some_and(|e| e.secrets.iter().any(|s| s.value == SENTINEL))
    });
    assert!(loaded);
    let text = v.read_with(cx, |v, cx| {
        let (a, b) = v.rows(cx);
        format!("{a:?}{b:?}{:?}", v.everything_rows(cx))
    });
    assert!(!text.contains(SENTINEL), "{text}");
    assert!(text.contains("token"));
}

#[gpui::test]
fn a_new_keychain_secret_lands_in_the_store_and_in_no_collection_file(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    save(v, vec![edit("apikey", TYPED, true, Place::Request)], cx);
    assert_eq!(
        v.read_with(cx, |v, _| v.message().map(str::to_string)),
        Some("Saved".into())
    );
    assert_eq!(stored(&fx, "dev", "apikey").as_deref(), Some(TYPED));
    let files = collection_text(&fx.root);
    assert!(!files.contains(TYPED), "{files}");
    assert!(!files.contains(SENTINEL));
    let rows = v.read_with(cx, |v, cx| format!("{:?}", v.everything_rows(cx)));
    assert!(!rows.contains(TYPED));
}

#[gpui::test]
fn a_plain_value_made_secret_moves_to_the_store_and_leaves_the_file(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    save(v, vec![edit("plain", TYPED, true, Place::Environment)], cx);
    assert_eq!(stored(&fx, "dev", "plain").as_deref(), Some(TYPED));
    let dev = std::fs::read_to_string(fx.root.join("environments/dev.toml")).unwrap();
    assert!(!dev.contains("plain = "), "{dev}");
    assert!(dev.contains("env-host"), "other vars stay: {dev}");
}

#[gpui::test]
fn a_file_mode_secret_goes_to_the_secrets_file_only(cx: &mut TestAppContext) {
    let fx = fixture(cx, "file");
    let (v, cx) = &mut view(&fx, cx);
    save(v, vec![edit("fnew", TYPED, true, Place::Environment)], cx);
    let secrets = std::fs::read_to_string(fx.root.join("environments/file.secrets.toml")).unwrap();
    assert!(secrets.contains(TYPED));
    assert!(secrets.contains(SENTINEL), "existing secrets kept");
    assert!(!collection_text(&fx.root).contains(TYPED));
}

#[gpui::test]
fn folder_collection_and_request_edits_go_to_their_own_place(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    save(
        v,
        vec![
            edit("fvar", "1", false, Place::Folder(0)),
            edit("cvar", "2", false, Place::Collection),
            edit("rvar", "3", false, Place::Request),
            edit("evar", "4", false, Place::Environment),
        ],
        cx,
    );
    let read = |p: &str| std::fs::read_to_string(fx.root.join(p)).unwrap();
    assert!(read("api/folder.toml").contains("fvar"));
    assert!(read("collection.toml").contains("cvar"));
    assert!(read("environments/dev.toml").contains("evar"));
    let vars = fx.tab.read_with(cx, |t, _| t.draft.vars.clone());
    assert!(vars.iter().any(|v| v.name == "rvar" && v.value == "3"));
    assert!(v.read_with(cx, |v, _| v.pending().is_empty()));
}

#[gpui::test]
fn a_secret_without_keychain_binding_stops_and_keeps_the_plain_value(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    // Unbind by pointing the data dir's binding elsewhere: the store write fails.
    let (v, cx) = &mut view(&fx, cx);
    let other = tempfile::tempdir().unwrap();
    v.update(cx, |v, cx| {
        v.pending = vec![edit("plain", TYPED, true, Place::Environment)];
        let s = v.snapshot(cx);
        let mut b = StoreBackend {
            root: s.root.clone(),
            env: s.env.clone(),
            env_loaded: true,
            store: s.store,
            data: Some(DataDir::at(other.path().join("data"))),
            stores: fx.store.clone(),
            folders: Vec::new(),
            collection: s.collection.clone(),
            request_ops: Vec::new(),
        };
        let r = run_edits(&v.pending, s.env.as_ref(), &[], &[], &mut b);
        assert_eq!(r.saved, 0);
        assert!(r.error.is_some());
    });
    let dev = std::fs::read_to_string(fx.root.join("environments/dev.toml")).unwrap();
    assert!(dev.contains("plain = "), "the plain value stays: {dev}");
    assert_eq!(stored(&fx, "dev", "plain"), None);
}

#[gpui::test]
fn the_edit_panel_limits_a_secret_to_the_environment(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    v.update_in(cx, |v, window, cx| {
        v.open_editor(Some("region".into()), window, cx);
        assert_eq!(v.editor.as_ref().unwrap().place, Place::Request);
        v.set_secret(true, window, cx);
        assert_eq!(v.editor.as_ref().unwrap().place, Place::Environment);
        v.set_place(Place::Collection, cx);
        assert_eq!(v.editor.as_ref().unwrap().place, Place::Environment);
        v.apply_editor(false, window, cx);
        let p = &v.pending()[0];
        assert!(p.secret);
        assert_eq!(
            p.value.expose(),
            "eu",
            "the typed value moved to the masked input"
        );
    });
    let (used, _) = v.read_with(cx, |v, cx| v.rows(cx));
    let region = used.iter().find(|r| r.name == "region").unwrap();
    assert!(region.unsaved);
    assert_eq!(region.value, MASK);
}

#[gpui::test]
fn unchecking_secret_waits_for_the_plain_text_confirmation(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    v.update_in(cx, |v, window, cx| {
        v.open_editor(Some("token".into()), window, cx);
        assert!(v.editor.as_ref().unwrap().secret);
        v.set_secret(false, window, cx);
        v.apply_editor(false, window, cx);
        assert!(v.pending().is_empty());
        assert_eq!(
            v.message(),
            Some("Confirm writing the value in plain text first")
        );
        v.editor.as_mut().unwrap().form.confirm_plain();
        // `token` is a credential name, so its value is typed in the masked input.
        v.secret_input
            .update(cx, |i, cx| i.set_value("now-plain", window, cx));
        v.apply_editor(false, window, cx);
        assert_eq!(v.pending().len(), 1);
    });
}

#[derive(Default)]
struct Log(Vec<String>, Option<&'static str>);

impl Backend for Log {
    fn set_secret(&mut self, n: &str, _: &SecretValue) -> Result<(), String> {
        self.hit(format!("set_secret {n}"))
    }
    fn delete_secret(&mut self, n: &str) -> Result<(), String> {
        self.hit(format!("delete_secret {n}"))
    }
    fn set_env_var(&mut self, n: &str, _: &str) -> Result<(), String> {
        self.hit(format!("set_env_var {n}"))
    }
    fn remove_env_var(&mut self, n: &str) -> Result<(), String> {
        self.hit(format!("remove_env_var {n}"))
    }
    fn set_folder_var(&mut self, _: usize, n: &str, _: &str) -> Result<(), String> {
        self.hit(format!("set_folder_var {n}"))
    }
    fn set_collection_var(&mut self, n: &str, _: &str) -> Result<(), String> {
        self.hit(format!("set_collection_var {n}"))
    }
    fn set_request_var(&mut self, n: &str, _: &str) -> Result<(), String> {
        self.hit(format!("set_request_var {n}"))
    }
    fn remove_request_var(&mut self, n: &str) -> Result<(), String> {
        self.hit(format!("remove_request_var {n}"))
    }
    fn rename_request_var(&mut self, f: &str, t: &str) -> Result<(), String> {
        self.hit(format!("rename_request_var {f} {t}"))
    }
}

impl Log {
    fn hit(&mut self, c: String) -> Result<(), String> {
        let fail = self.1.is_some_and(|f| f == c);
        self.0.push(c);
        if fail { Err("boom".into()) } else { Ok(()) }
    }
}

#[test]
fn run_edits_plans_each_edit_against_the_state_the_earlier_ones_left() {
    let mut log = Log::default();
    let edits = [
        edit("k", "v", false, Place::Environment),
        edit("k", "s", true, Place::Environment),
    ];
    let r = run_edits(&edits, None, &[], &[], &mut log);
    assert_eq!(r.saved, 2);
    assert_eq!(log.0, ["set_env_var k", "set_secret k", "remove_env_var k"]);
}

#[test]
fn run_edits_stops_at_the_first_failure() {
    let mut log = Log(Vec::new(), Some("set_folder_var b"));
    let edits = [
        edit("a", "1", false, Place::Collection),
        edit("b", "2", false, Place::Folder(0)),
        edit("c", "3", false, Place::Request),
    ];
    let r = run_edits(&edits, None, &[], &[], &mut log);
    assert_eq!(r.saved, 1);
    assert_eq!(r.error, Some(("b".into(), "boom".into())));
    assert_eq!(log.0.len(), 2, "c never ran");
}

#[test]
fn the_title_names_the_request() {
    assert_eq!(title("Get user"), "Variables — Get user");
    assert_eq!(title(""), "Variables");
}

/// AC8: no `tracing` call in the files this view owns can carry a value.
#[test]
fn no_tracing_call_in_the_owned_files_logs_a_value() {
    let sources = [
        include_str!("../variables.rs"),
        include_str!("model.rs"),
        include_str!("backend.rs"),
        include_str!("../request/vars.rs"),
    ];
    for src in sources {
        for line in src.lines().filter(|l| l.contains("tracing::")) {
            assert!(
                !line.contains("expose") && !line.contains("value"),
                "a tracing call names a value: {line}"
            );
        }
    }
}

// ---- review round 1 ----

fn read(fx: &Fx, p: &str) -> String {
    std::fs::read_to_string(fx.root.join(p)).unwrap()
}

/// f-jf4z input A: a second Save while the file-mode environment reloads must not write a
/// partial environment (it would empty file.secrets.toml).
#[gpui::test]
fn save_is_refused_while_the_environment_loads(cx: &mut TestAppContext) {
    let fx = fixture(cx, "file");
    let (v, cx) = &mut view(&fx, cx);
    let root = fx.root.clone();
    fx.ws.update(cx, |w, cx| w.reload_environment(&root, cx));
    v.update(cx, |v, cx| {
        v.hold(vec![edit("second", "2", false, Place::Environment)], cx);
        v.save(cx);
        assert!(!v.saving, "nothing started");
        let m = v.message().unwrap_or_default().to_string();
        assert!(m.contains("still loading"), "{m}");
        assert_eq!(v.pending().len(), 1, "the edit stays pending");
    });
    cx.run_until_parked();
    assert!(read(&fx, "environments/file.secrets.toml").contains(SENTINEL));
    assert!(!read(&fx, "environments/file.toml").contains("second"));
    // Once loaded, the same Save goes through and keeps the secrets file.
    save(v, vec![edit("second", "2", false, Place::Environment)], cx);
    assert!(read(&fx, "environments/file.toml").contains("second"));
    assert!(read(&fx, "environments/file.secrets.toml").contains(SENTINEL));
}

/// f-jf4z input B: an edit made for dev must not land in another environment after a switch.
#[gpui::test]
fn save_is_refused_after_switching_environment(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    v.update_in(cx, |v, window, cx| {
        v.open_editor(Some("host".into()), window, cx);
        v.set_place(Place::Environment, cx);
        v.apply_editor(false, window, cx);
    });
    let before = read(&fx, "environments/file.toml");
    fx.ws
        .update(cx, |w, cx| w.set_environment(Some("file"), cx).unwrap());
    // Mid-switch: an empty placeholder environment, still loading.
    v.update(cx, |v, cx| {
        v.save(cx);
        assert!(!v.saving);
    });
    cx.run_until_parked();
    // Loaded, but not the environment the edit was made for.
    v.update(cx, |v, cx| {
        v.save(cx);
        assert!(!v.saving);
        assert!(v.message().unwrap_or_default().contains("for dev"));
    });
    cx.run_until_parked();
    assert_eq!(read(&fx, "environments/file.toml"), before);
}

/// f-jf4z: the backend itself never writes an environment that is not loaded.
#[gpui::test]
fn the_backend_refuses_an_environment_that_is_not_loaded(cx: &mut TestAppContext) {
    let fx = fixture(cx, "file");
    let (v, cx) = &mut view(&fx, cx);
    let before = read(&fx, "environments/file.toml");
    v.update(cx, |v, cx| {
        let s = v.snapshot(cx);
        let (data, stores) = v.workspace.read(cx).vault_handle();
        let mut b = StoreBackend {
            root: s.root.clone(),
            env: s.env.clone(),
            env_loaded: false,
            store: s.store,
            data,
            stores,
            folders: Vec::new(),
            collection: s.collection.clone(),
            request_ops: Vec::new(),
        };
        let r = run_edits(
            &[edit("x", "1", false, Place::Environment)],
            s.env.as_ref(),
            &[],
            &[],
            &mut b,
        );
        assert_eq!(r.saved, 0);
    });
    assert_eq!(read(&fx, "environments/file.toml"), before);
}

/// f-d7hy: a listed secret with no stored value is a secret, not a plain variable.
#[gpui::test]
fn an_unresolved_secret_stays_a_secret(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    let (used, _) = v.read_with(cx, |v, cx| v.rows(cx));
    let ghost = used.iter().find(|r| r.name == "ghost").unwrap();
    assert!(ghost.missing && ghost.secret, "{ghost:?}");
    let all = v.read_with(cx, |v, cx| v.everything_rows(cx));
    assert!(all.iter().any(|r| r.name == "ghost" && r.secret));
    v.update_in(cx, |v, window, cx| {
        v.open_editor(Some("ghost".into()), window, cx);
        let ed = v.editor.as_ref().unwrap();
        assert!(ed.secret && ed.was_secret);
        assert!(ed.existing.env_secret, "Remove from dev is offered");
        v.secret_input
            .update(cx, |i, cx| i.set_value(TYPED, window, cx));
        v.apply_editor(false, window, cx);
    });
    v.update(cx, |v, cx| v.save(cx));
    cx.run_until_parked();
    assert_eq!(stored(&fx, "dev", "ghost").as_deref(), Some(TYPED));
    assert!(!read(&fx, "environments/dev.toml").contains(TYPED));
}

/// f-2zpz: no edit can join the pending list while a Save runs.
#[gpui::test]
fn edits_wait_while_a_save_runs(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    v.update_in(cx, |v, window, cx| {
        v.hold(
            vec![
                edit("a", "1", false, Place::Collection),
                edit("b", "2", false, Place::Collection),
            ],
            cx,
        );
        v.save(cx);
        assert!(v.saving);
        v.open_editor(Some("a".into()), window, cx);
        v.value_input
            .update(cx, |i, cx| i.set_value("changed", window, cx));
        v.apply_editor(false, window, cx);
        assert_eq!(v.pending().len(), 2, "the edit was refused");
    });
    cx.run_until_parked();
    v.read_with(cx, |v, _| assert!(v.pending().is_empty()));
    assert!(read(&fx, "collection.toml").contains("a = \"1\""));
}

/// f-cexy: the view follows the tab in front.
#[gpui::test]
fn the_view_follows_the_active_tab(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let ws = fx.ws.clone();
    let (root_view, cx) = cx.add_window_view(|window, cx| WorkspaceView::new(ws, window, cx));
    root_view.update_in(cx, |r, window, cx| r.open_variables(None, window, cx));
    let v = root_view.read_with(cx, |r, _| r.variables_view()).unwrap();
    assert_eq!(
        v.read_with(cx, |v, _| v.tab().cloned()),
        Some(fx.tab.clone())
    );
    let b = fx
        .ws
        .update(cx, |w, cx| w.new_scratch_tab("{{other}}".into(), cx));
    fx.ws.update(cx, |w, cx| {
        let ix = w.tabs().iter().position(|t| *t == b).unwrap();
        w.activate_tab(ix, cx)
    });
    cx.run_until_parked();
    assert_eq!(v.read_with(cx, |v, _| v.tab().cloned()), Some(b));
}

/// f-a0m0: a plain request variable whose value uses a secret is edited as plain.
#[gpui::test]
fn a_plain_value_that_uses_a_secret_is_edited_as_plain(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    v.update_in(cx, |v, window, cx| {
        v.open_editor(Some("greet".into()), window, cx);
        let ed = v.editor.as_ref().unwrap();
        assert!(!ed.secret && !ed.was_secret);
        assert_eq!(ed.place, Place::Request);
        assert_eq!(v.value_input.read(cx).value().as_ref(), "Hi {{token}}");
    });
}

/// f-5xnp: Secret on a request variable takes it out of the request on Save.
#[gpui::test]
fn a_request_variable_made_secret_leaves_the_request(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    v.update_in(cx, |v, window, cx| {
        v.open_editor(Some("region".into()), window, cx);
        v.set_secret(true, window, cx);
        v.apply_editor(false, window, cx);
        v.save(cx);
    });
    cx.run_until_parked();
    assert_eq!(stored(&fx, "dev", "region").as_deref(), Some("eu"));
    let vars = fx.tab.read_with(cx, |t, _| t.draft.vars.clone());
    assert!(vars.iter().all(|v| v.name != "region"), "{vars:?}");
}

/// f-5xnp: Secret is off, with the reason, for a folder or collection variable.
#[gpui::test]
fn secret_is_disabled_for_folder_and_collection_variables(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    v.update_in(cx, |v, window, cx| {
        for name in ["host", "spare"] {
            v.open_editor(Some(name.into()), window, cx);
            assert_eq!(
                v.editor.as_ref().unwrap().secret_lock,
                Some(SHARED_SECRET_NOTE)
            );
            v.set_secret(true, window, cx);
            assert!(!v.editor.as_ref().unwrap().secret, "{name} stays plain");
        }
        v.open_editor(Some("region".into()), window, cx);
        assert_eq!(v.editor.as_ref().unwrap().secret_lock, None);
    });
}

/// f-ybnt: request rows can be removed and renamed.
#[gpui::test]
fn request_variables_can_be_removed_and_renamed(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    fx.tab.update(cx, |t, cx| {
        t.edit(
            |d| {
                d.vars.push(Var {
                    name: "region".into(),
                    value: "dup".into(),
                })
            },
            cx,
        )
    });
    let (v, cx) = &mut view(&fx, cx);
    v.update_in(cx, |v, window, cx| {
        v.request_action("region".into(), true, window, cx);
        v.name_input
            .update(cx, |i, cx| i.set_value("zone", window, cx));
        v.apply_editor(false, window, cx);
        v.request_action("greet".into(), false, window, cx);
        assert_eq!(v.pending().len(), 2);
        v.save(cx);
    });
    cx.run_until_parked();
    let vars = fx.tab.read_with(cx, |t, _| t.draft.vars.clone());
    let names: Vec<_> = vars
        .iter()
        .map(|v| (v.name.as_str(), v.value.as_str()))
        .collect();
    assert_eq!(
        names,
        [("zone", "eu"), ("api_token", "abc123"), ("region", "dup")],
        "rename keeps the value and fixes the duplicate; remove drops greet"
    );
}

/// f-psv2: a credential-named plain value is masked in rows, layers and the edit panel.
#[gpui::test]
fn credential_names_are_masked(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    let (used, _) = v.read_with(cx, |v, cx| v.rows(cx));
    let tok = used.iter().find(|r| r.name == "api_token").unwrap();
    assert_eq!(tok.value, MASK);
    assert!(!tok.secret);
    assert!(
        tok.layers.iter().all(|l| l.text == MASK),
        "{:?}",
        tok.layers
    );
    assert!(!format!("{used:?}").contains("abc123"));
    v.update_in(cx, |v, window, cx| {
        v.open_editor(Some("api_token".into()), window, cx);
        assert!(!v.editor.as_ref().unwrap().secret);
        assert!(v.editor.as_ref().unwrap().masked());
        assert_eq!(v.secret_input.read(cx).value().as_ref(), "abc123");
        assert_eq!(v.value_input.read(cx).value().as_ref(), "");
    });
    // f-br33: a pending plain value under a credential name is masked too, in the row and in
    // the "show everything" row.
    v.update(cx, |v, cx| {
        v.hold(
            vec![
                edit("api_token", "pend-req-9", false, Place::Request),
                edit("token", "pend-env-9", false, Place::Environment),
            ],
            cx,
        )
    });
    let (used, unused) = v.read_with(cx, |v, cx| v.rows(cx));
    let tok = used.iter().find(|r| r.name == "api_token").unwrap();
    assert!(tok.unsaved);
    assert_eq!(tok.value, MASK);
    let all = v.read_with(cx, |v, cx| v.everything_rows(cx));
    let db = all.iter().find(|r| r.name == "token").unwrap();
    assert!(db.unsaved);
    assert_eq!(db.value, MASK);
    let text = format!("{used:?}{unused:?}{all:?}");
    assert!(!text.contains("pend-req-9") && !text.contains("pend-env-9"));
}

/// f-gh5p: renaming a variable with a pending Secret edit keeps the typed value.
#[gpui::test]
fn a_rename_after_a_pending_secret_keeps_the_value(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    v.update_in(cx, |v, window, cx| {
        v.open_editor(Some("region".into()), window, cx);
        v.set_secret(true, window, cx);
        v.apply_editor(false, window, cx);
        v.request_action("region".into(), true, window, cx);
        let ed = v.editor.as_ref().unwrap();
        assert!(!ed.secret && !ed.masked());
        assert_eq!(v.value_input.read(cx).value().as_ref(), "eu");
        assert_eq!(v.secret_input.read(cx).value().as_ref(), "");
    });
}

// ---- review round 2: the save path ----

/// f-dwt0: a folder edit made on one request is not saved while another request is in front,
/// and lands in its own folder once its request is back.
#[gpui::test]
fn save_waits_for_the_request_the_edits_were_made_for(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    v.update_in(cx, |v, window, cx| {
        v.open_editor(Some("host".into()), window, cx);
        assert_eq!(v.editor.as_ref().unwrap().place, Place::Folder(0));
        v.value_input
            .update(cx, |i, cx| i.set_value("moved-host", window, cx));
        v.apply_editor(false, window, cx);
        assert_eq!(v.pending().len(), 1);
    });
    let b = fx
        .ws
        .update(cx, |w, cx| w.new_scratch_tab("{{other}}".into(), cx));
    let activate = |t: &Entity<RequestTab>, cx: &mut VisualTestContext| {
        let t = t.clone();
        fx.ws.update(cx, |w, cx| {
            let ix = w.tabs().iter().position(|x| *x == t).unwrap();
            w.activate_tab(ix, cx)
        });
        cx.run_until_parked();
    };
    activate(&b, cx);
    v.update_in(cx, |v, window, cx| {
        assert_eq!(v.tab(), Some(&b));
        v.save(cx);
        assert!(!v.saving);
        let m = v.message().unwrap_or_default().to_string();
        assert!(m.contains("front"), "{m}");
        // Apply refuses an edit for the request in front.
        v.open_editor(None, window, cx);
        v.name_input
            .update(cx, |i, cx| i.set_value("other", window, cx));
        v.set_place(Place::Request, cx);
        v.apply_editor(false, window, cx);
        assert_eq!(v.pending().len(), 1, "the edit for B was refused");
    });
    cx.run_until_parked();
    assert!(!read(&fx, "api/folder.toml").contains("moved-host"));
    activate(&fx.tab, cx);
    v.update(cx, |v, cx| v.save(cx));
    cx.run_until_parked();
    assert!(read(&fx, "api/folder.toml").contains("moved-host"));
    assert!(v.read_with(cx, |v, _| v.pending().is_empty()));
}

/// f-8jtj: a pending folder edit does not unlock Secret.
#[gpui::test]
fn a_pending_folder_edit_keeps_secret_locked(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    v.update_in(cx, |v, window, cx| {
        v.open_editor(Some("host".into()), window, cx);
        v.value_input
            .update(cx, |i, cx| i.set_value("h2", window, cx));
        v.apply_editor(false, window, cx);
        v.open_editor(Some("host".into()), window, cx);
        assert_eq!(
            v.editor.as_ref().unwrap().secret_lock,
            Some(SHARED_SECRET_NOTE)
        );
        v.set_secret(true, window, cx);
        assert!(!v.editor.as_ref().unwrap().secret);
    });
}

/// f-n8nj and I4 in the view: a rename reopened under its new name carries on, and Secret stays
/// off while renaming.
#[gpui::test]
fn a_reopened_rename_carries_on(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    v.update_in(cx, |v, window, cx| {
        v.request_action("region".into(), true, window, cx);
        v.set_secret(true, window, cx);
        assert!(!v.editor.as_ref().unwrap().secret);
        v.name_input
            .update(cx, |i, cx| i.set_value("zone", window, cx));
        v.apply_editor(false, window, cx);
        v.open_editor(Some("region".into()), window, cx);
        assert_eq!(
            v.editor.as_ref().unwrap().rename_from.as_deref(),
            Some("region")
        );
        assert_eq!(v.name_input.read(cx).value().as_ref(), "zone");
        v.value_input
            .update(cx, |i, cx| i.set_value("us", window, cx));
        v.apply_editor(false, window, cx);
        assert_eq!(v.pending().len(), 1);
        v.save(cx);
    });
    cx.run_until_parked();
    let vars = fx.tab.read_with(cx, |t, _| t.draft.vars.clone());
    assert!(vars.iter().any(|v| v.name == "zone" && v.value == "us"));
    assert!(vars.iter().all(|v| v.name != "region"), "{vars:?}");
    assert!(stored(&fx, "dev", "zone").is_none());
}

// ---- past the round cap ----

/// f-hfsv: "Remove from dev" on a name the request also sets removes it from dev, as a plain
/// variable and as a secret, and leaves the request's own value.
#[gpui::test]
fn remove_from_env_removes_the_environment_layer(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    fx.tab.update(cx, |t, cx| {
        t.edit(
            |d| {
                d.vars.push(Var {
                    name: "host".into(),
                    value: "req-host".into(),
                });
                d.vars.push(Var {
                    name: "token".into(),
                    value: "req-token".into(),
                });
            },
            cx,
        )
    });
    let (v, cx) = &mut view(&fx, cx);
    v.update_in(cx, |v, window, cx| {
        for name in ["host", "token"] {
            v.open_editor(Some(name.into()), window, cx);
            assert_eq!(v.editor.as_ref().unwrap().place, Place::Request);
            v.remove_from_env(window, cx);
        }
        assert_eq!(v.pending().len(), 2);
        v.save(cx);
    });
    cx.run_until_parked();
    assert!(!read(&fx, "environments/dev.toml").contains("env-host"));
    assert!(stored(&fx, "dev", "token").is_none());
    let vars = fx.tab.read_with(cx, |t, _| t.draft.vars.clone());
    assert!(
        vars.iter()
            .any(|v| v.name == "host" && v.value == "req-host")
    );
    assert!(
        vars.iter()
            .any(|v| v.name == "token" && v.value == "req-token")
    );
}

// ---- closing with unsaved edits (f-hy9t) ----

fn watch_dismiss(
    v: &Entity<VariablesView>,
    cx: &mut VisualTestContext,
) -> std::rc::Rc<std::cell::Cell<bool>> {
    let done = std::rc::Rc::new(std::cell::Cell::new(false));
    let d = done.clone();
    cx.update(|_, cx| {
        cx.subscribe(v, move |_, _: &DismissEvent, _| d.set(true))
            .detach()
    });
    done
}

/// Closing with nothing pending closes at once, as before.
#[gpui::test]
fn closing_with_nothing_pending_closes(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    let dismissed = watch_dismiss(v, cx);
    v.update_in(cx, |v, window, cx| v.close(window, cx));
    assert!(dismissed.get());
}

/// Closing with pending edits asks; Cancel keeps the view and the edits.
#[gpui::test]
fn closing_with_pending_edits_asks_and_cancel_keeps_them(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    let dismissed = watch_dismiss(v, cx);
    v.update_in(cx, |v, window, cx| {
        v.hold(vec![edit("plain", "kept", false, Place::Environment)], cx);
        v.close(window, cx);
        assert!(v.asking_to_close());
    });
    assert!(!dismissed.get(), "the edits were not dropped silently");
    v.update_in(cx, |v, window, cx| {
        v.answer_close(CloseAnswer::Cancel, window, cx);
        assert!(!v.asking_to_close());
        assert_eq!(v.pending().len(), 1);
    });
    cx.run_until_parked();
    assert!(!dismissed.get());
}

/// Discard closes without writing anything.
#[gpui::test]
fn close_and_discard_closes_without_writing(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    let dismissed = watch_dismiss(v, cx);
    v.update_in(cx, |v, window, cx| {
        v.hold(
            vec![edit("plain", "dropped", false, Place::Environment)],
            cx,
        );
        v.close(window, cx);
        v.answer_close(CloseAnswer::Discard, window, cx);
    });
    cx.run_until_parked();
    assert!(dismissed.get());
    assert!(!read(&fx, "environments/dev.toml").contains("dropped"));
}

/// Save writes the edits, then closes.
#[gpui::test]
fn close_and_save_writes_then_closes(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    let dismissed = watch_dismiss(v, cx);
    v.update_in(cx, |v, window, cx| {
        v.hold(
            vec![edit("plain", "written", false, Place::Environment)],
            cx,
        );
        v.close(window, cx);
        v.answer_close(CloseAnswer::Save, window, cx);
    });
    cx.run_until_parked();
    assert!(read(&fx, "environments/dev.toml").contains("written"));
    assert!(dismissed.get());
}

/// A blocked Save keeps the view open with the block note.
#[gpui::test]
fn close_and_save_when_blocked_stays_open_with_the_note(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    let dismissed = watch_dismiss(v, cx);
    v.update(cx, |v, cx| {
        v.hold(vec![edit("plain", "waits", false, Place::Environment)], cx)
    });
    let root = fx.root.clone();
    fx.ws.update(cx, |w, cx| w.reload_environment(&root, cx));
    v.update_in(cx, |v, window, cx| {
        v.close(window, cx);
        v.answer_close(CloseAnswer::Save, window, cx);
        assert!(!v.saving);
        let m = v.message().unwrap_or_default().to_string();
        assert!(m.contains("still loading"), "{m}");
        assert_eq!(v.pending().len(), 1);
    });
    cx.run_until_parked();
    assert!(!dismissed.get());
    assert!(!read(&fx, "environments/dev.toml").contains("waits"));
}

// ---- data-loss fixes ----

/// f-pzd7: Apply on a secret whose input was left empty keeps the stored secret.
#[gpui::test]
fn an_untouched_secret_apply_keeps_the_secret(cx: &mut TestAppContext) {
    for env in ["dev", "file"] {
        let fx = fixture(cx, env);
        let name = if env == "dev" { "token" } else { "fkey" };
        let (v, cx) = &mut view(&fx, cx);
        v.update_in(cx, |v, window, cx| {
            v.open_editor(Some(name.into()), window, cx);
            assert!(v.editor.as_ref().unwrap().secret);
            v.apply_editor(false, window, cx);
            assert!(v.pending().is_empty(), "nothing changed");
            v.save(cx);
        });
        cx.run_until_parked();
        if env == "dev" {
            assert_eq!(stored(&fx, "dev", "token").as_deref(), Some(SENTINEL));
        } else {
            assert!(read(&fx, "environments/file.secrets.toml").contains(SENTINEL));
        }
    }
}

/// f-pzd7: unchecking Secret with nothing typed is refused: the stored value is never shown,
/// so writing the empty input would blank it. A typed value is written and the secret removed.
#[gpui::test]
fn unchecking_secret_needs_a_typed_value(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    v.update_in(cx, |v, window, cx| {
        v.open_editor(Some("token".into()), window, cx);
        v.set_secret(false, window, cx);
        v.editor.as_mut().unwrap().form.confirm_plain();
        v.apply_editor(false, window, cx);
        assert!(v.pending().is_empty(), "the empty value was refused");
        let m = v.message().unwrap_or_default().to_string();
        assert!(m.contains("Type the value"), "{m}");
        v.save(cx);
    });
    cx.run_until_parked();
    assert_eq!(stored(&fx, "dev", "token").as_deref(), Some(SENTINEL));
    assert!(!read(&fx, "environments/dev.toml").contains("token ="));
    v.update_in(cx, |v, window, cx| {
        // `token` is a credential name, so its value is typed in the masked input.
        v.secret_input
            .update(cx, |i, cx| i.set_value("now-plain", window, cx));
        v.apply_editor(false, window, cx);
        assert_eq!(v.pending().len(), 1);
        v.save(cx);
    });
    cx.run_until_parked();
    assert!(read(&fx, "environments/dev.toml").contains("now-plain"));
    assert!(stored(&fx, "dev", "token").is_none());
}

/// f-1xe3: a Save that planned for keychain mode must not write after the store moved to file.
#[gpui::test]
fn the_backend_refuses_a_plain_write_after_the_store_moved_to_file(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let id = CollectionId::parse(ID).unwrap();
    write(
        fx.root.join("environments/kc.toml"),
        "secrets = \"keychain\"\nsecret_names = [\"A\", \"B\"]\n[vars]\nhost = \"h\"\n",
    );
    for n in ["A", "B"] {
        fx.store
            .set(
                &secret_account(&id, "kc", n),
                &SecretValue::new(format!("val-{n}")),
            )
            .unwrap();
    }
    let data = DataDir::at(fx._dir.path().join("data"));
    let mut b = StoreBackend {
        root: fx.root.clone(),
        env: Some(wisp_core::request::Environment {
            name: "kc".into(),
            vars: vec![Var {
                name: "host".into(),
                value: "h".into(),
            }],
            secrets: Vec::new(),
        }),
        env_loaded: true,
        store: Store::Keychain,
        data: Some(data.clone()),
        stores: fx.store.clone(),
        folders: Vec::new(),
        collection: Default::default(),
        request_ops: Vec::new(),
    };
    wisp_storage::vault::migrate_to_file(
        &fx.root,
        "kc",
        &id,
        &*fx.store,
        false,
        &wisp_storage::vault::VaultCtx::new(data),
    )
    .unwrap();
    let before = read(&fx, "environments/kc.secrets.toml");
    assert!(b.set_env_var("host", "x").is_err());
    assert!(b.remove_env_var("host").is_err());
    let after = read(&fx, "environments/kc.secrets.toml");
    assert_eq!(before, after);
    assert!(
        after.contains("val-A") && after.contains("val-B"),
        "{after}"
    );
}

/// f-1xe3: the store menu and `env_action` wait while a Save runs.
#[gpui::test]
fn store_actions_wait_while_a_save_runs(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    v.update(cx, |v, cx| {
        v.hold(vec![edit("a", "1", false, Place::Collection)], cx);
        v.save(cx);
        assert!(v.saving);
        v.env_action(EnvAction::MoveToFile { allow_drop: false }, cx);
        assert_eq!(v.message(), Some("Wait for the save to finish"));
    });
    cx.run_until_parked();
    let dev = read(&fx, "environments/dev.toml");
    assert!(dev.contains("keychain"), "the store did not move: {dev}");
}

/// AC10: a store move from the menu or palette (the root's `move_secrets`) is refused while a
/// Save is in flight, exactly like the view's own buttons.
#[gpui::test]
fn a_store_move_from_the_menu_waits_while_a_save_runs(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let ws = fx.ws.clone();
    let (root_view, cx) = cx.add_window_view(|window, cx| WorkspaceView::new(ws, window, cx));
    root_view.update_in(cx, |r, window, cx| r.open_variables(None, window, cx));
    let v = root_view.read_with(cx, |r, _| r.variables_view()).unwrap();
    v.update(cx, |v, cx| {
        v.hold(vec![edit("a", "1", false, Place::Collection)], cx);
        v.save(cx);
        assert!(v.saving);
    });
    root_view.update_in(cx, |r, window, cx| r.move_secrets(false, window, cx));
    assert_eq!(
        v.read_with(cx, |v, _| v.message().map(str::to_string)),
        Some("Wait for the save to finish".to_string())
    );
    cx.run_until_parked();
    let dev = read(&fx, "environments/dev.toml");
    assert!(dev.contains("keychain"), "the store did not move: {dev}");
}

/// f-zgw8: a request variable that a folder also sets cannot be made secret.
#[gpui::test]
fn a_request_variable_shadowed_by_a_folder_cannot_be_made_secret(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    fx.tab.update(cx, |t, cx| {
        t.edit(
            |d| {
                d.vars.push(Var {
                    name: "host".into(),
                    value: "mine".into(),
                })
            },
            cx,
        )
    });
    let (v, cx) = &mut view(&fx, cx);
    v.update_in(cx, |v, window, cx| {
        v.open_editor(Some("host".into()), window, cx);
        v.set_secret(true, window, cx);
        let ed = v.editor.as_ref().unwrap();
        assert!(!ed.secret);
        assert_eq!(ed.secret_lock, Some(model::SHADOWED_SECRET_NOTE));
    });
}

/// f-ncnw: a tab closed while its Save runs keeps its request edits pending.
#[gpui::test]
fn a_tab_closed_mid_save_keeps_its_request_edits_pending(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    v.update(cx, |v, cx| {
        v.hold(
            vec![
                edit("rv", "1", false, Place::Request),
                edit("a", "1", false, Place::Collection),
            ],
            cx,
        );
        v.save(cx);
        assert!(v.saving);
    });
    let tab = fx.tab.clone();
    fx.ws.update(cx, |w, cx| w.close_tab_entity(&tab, cx));
    cx.run_until_parked();
    v.read_with(cx, |v, _| {
        assert_eq!(v.pending().len(), 1, "{:?}", v.pending());
        assert_eq!(v.pending()[0].place, Place::Request);
        let m = v.message().unwrap_or_default();
        assert!(
            m.contains("was closed: request-variable changes were not applied"),
            "{m}"
        );
        assert!(!m.contains("Saved"));
    });
    assert!(read(&fx, "collection.toml").contains("a = \"1\""));
}

/// f-nq6w: a removal for another layer does not replace a pending edit for the name.
#[gpui::test]
fn remove_from_env_refuses_while_a_request_edit_is_pending(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    v.update_in(cx, |v, window, cx| {
        v.hold(vec![edit("plain", "x", false, Place::Request)], cx);
        v.open_editor(Some("plain".into()), window, cx);
        v.remove_from_env(window, cx);
        assert_eq!(v.pending().len(), 1);
        assert_eq!(v.pending()[0].place, Place::Request);
        let m = v.message().unwrap_or_default().to_string();
        assert!(
            m.contains("plain already has an unsaved change for the request"),
            "{m}"
        );
    });
}

// ---- 215: lifetime ----

/// f-j6sz: closing during a Save shows no prompt and closes when it finishes; closing again
/// stays open.
#[gpui::test]
fn closing_while_saving_closes_after_the_save(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    let dismissed = watch_dismiss(v, cx);
    v.update_in(cx, |v, window, cx| {
        v.hold(vec![edit("a", "1", false, Place::Collection)], cx);
        v.save(cx);
        v.close(window, cx);
        assert!(!v.asking_to_close(), "no prompt over a running save");
        assert_eq!(v.message(), Some("Closes when the save finishes"));
    });
    cx.run_until_parked();
    assert!(dismissed.get());
    assert!(read(&fx, "collection.toml").contains("a = \"1\""));
    // A second close during the save stays open.
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    let dismissed = watch_dismiss(v, cx);
    v.update_in(cx, |v, window, cx| {
        v.hold(vec![edit("a", "1", false, Place::Collection)], cx);
        v.save(cx);
        v.close(window, cx);
        v.close(window, cx);
    });
    cx.run_until_parked();
    assert!(!dismissed.get());
}

/// f-j6sz: Cancel after Save from the close prompt keeps the view open.
#[gpui::test]
fn cancel_after_save_from_prompt_keeps_the_view_open(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    let dismissed = watch_dismiss(v, cx);
    v.update_in(cx, |v, window, cx| {
        v.hold(vec![edit("a", "1", false, Place::Collection)], cx);
        v.close(window, cx);
        v.answer_close(CloseAnswer::Save, window, cx);
        assert!(v.saving);
        v.answer_close(CloseAnswer::Cancel, window, cx);
    });
    cx.run_until_parked();
    assert!(!dismissed.get());
    v.read_with(cx, |v, _| assert!(v.pending().is_empty()));
}

/// f-j6sz: Discard waits while a Save runs.
#[gpui::test]
fn discard_waits_while_a_save_runs(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    v.update(cx, |v, cx| {
        v.hold(vec![edit("a", "1", false, Place::Collection)], cx);
        v.save(cx);
        v.discard(cx);
        assert_eq!(v.pending().len(), 1);
        assert_eq!(v.message(), Some("Wait for the save to finish"));
    });
    cx.run_until_parked();
    v.read_with(cx, |v, _| assert!(v.pending().is_empty()));
}

/// f-23f8: the workspace's pending count follows apply, discard and save.
#[gpui::test]
fn pending_variables_count_follows_apply_discard_and_save(cx: &mut TestAppContext) {
    let fx = fixture(cx, "dev");
    let (v, cx) = &mut view(&fx, cx);
    let count = |cx: &mut VisualTestContext| fx.ws.read_with(cx, |w, _| w.pending_variables());
    assert_eq!(count(cx), 0);
    v.update_in(cx, |v, window, cx| {
        v.open_editor(Some("spare".into()), window, cx);
        v.editor.as_mut().unwrap().form.set_place(Place::Collection);
        v.value_input
            .update(cx, |i, cx| i.set_value("y", window, cx));
        v.apply_editor(false, window, cx);
        assert_eq!(v.pending().len(), 1);
    });
    assert_eq!(count(cx), 1);
    v.update(cx, |v, cx| v.discard(cx));
    assert_eq!(count(cx), 0);
    v.update(cx, |v, cx| {
        v.hold(vec![edit("a", "1", false, Place::Collection)], cx)
    });
    assert_eq!(count(cx), 1);
    v.update(cx, |v, cx| v.save(cx));
    cx.run_until_parked();
    assert_eq!(count(cx), 0);
}
