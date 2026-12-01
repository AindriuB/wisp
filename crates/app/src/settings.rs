//! App settings stored as TOML.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, Item, value};

use crate::pretty::PRETTY_LIMIT;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitAxis {
    Vertical,
    Horizontal,
}

/// A collection and environment pair whose sends need confirming.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct GuardKey {
    pub collection_id: String,
    pub environment: String,
}

impl GuardKey {
    /// `"<id>:<env>"`.
    fn encode(&self) -> String {
        format!("{}:{}", self.collection_id, self.environment)
    }

    /// Split at the first `:`; empty id or environment is rejected.
    fn decode(s: &str) -> Option<Self> {
        let (id, env) = s.split_once(':')?;
        (!id.is_empty() && !env.is_empty()).then(|| Self {
            collection_id: id.to_string(),
            environment: env.to_string(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub theme: ThemeMode,
    pub split: SplitAxis,
    pub pretty_limit: u64,
    pub body_memory_limit: u64,
    /// Store response bodies in history.
    pub history_bodies: bool,
    /// Collections open at last write, in order.
    pub open_collections: Vec<PathBuf>,
    /// The active one of `open_collections`.
    pub active_collection: Option<PathBuf>,
    /// Collection and environment pairs that confirm before sending.
    pub confirm_send: BTreeSet<GuardKey>,
    /// Also trust the operating system's certificate store.
    pub system_trust: bool,
    /// An extra PEM CA file (absolute path).
    pub ca_bundle: Option<PathBuf>,
    /// Recently opened collections, most recent first.
    pub recent_collections: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            split: SplitAxis::Vertical,
            pretty_limit: PRETTY_LIMIT,
            body_memory_limit: wisp_core::body::DEFAULT_MEMORY_LIMIT,
            history_bodies: true,
            open_collections: Vec::new(),
            active_collection: None,
            confirm_send: BTreeSet::new(),
            system_trust: true,
            ca_bundle: None,
            recent_collections: Vec::new(),
        }
    }
}

/// How many recent collections are kept.
pub const RECENT_LIMIT: usize = 10;

/// Move `path` to the front of `recent`, dropping any earlier copy and capping the list.
pub fn push_recent(recent: &mut Vec<PathBuf>, path: &Path) {
    recent.retain(|p| p != path);
    recent.insert(0, path.to_path_buf());
    recent.truncate(RECENT_LIMIT);
}

/// Where the settings file lives: in an absolute data-dir override, else beside the executable
/// when portable, else in the config dir. A relative or empty override is ignored.
pub fn location(
    exe_dir: &Path,
    portable_marker: bool,
    config_dir: Option<&Path>,
    data_dir_override: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(o) = data_dir_override.filter(|o| o.is_absolute()) {
        return Some(o.join("settings.toml"));
    }
    if portable_marker {
        return Some(exe_dir.join("settings.toml"));
    }
    config_dir.map(|c| c.join("wisp").join("settings.toml"))
}

fn config_dir() -> Option<PathBuf> {
    let var = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library").join("Application Support"))
    } else if cfg!(windows) {
        var("APPDATA")
    } else {
        var("XDG_CONFIG_HOME")
            .filter(|p| p.is_absolute())
            .or_else(|| var("HOME").map(|h| h.join(".config")))
    }
}

pub fn settings_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let exe_dir = exe.parent()?;
    let portable = exe_dir.join("portable").exists();
    let over = std::env::var_os(wisp_storage::data_dir::OVERRIDE_ENV).map(PathBuf::from);
    location(exe_dir, portable, config_dir().as_deref(), over.as_deref())
}

fn theme_str(t: ThemeMode) -> &'static str {
    match t {
        ThemeMode::System => "system",
        ThemeMode::Light => "light",
        ThemeMode::Dark => "dark",
    }
}

fn split_str(s: SplitAxis) -> &'static str {
    match s {
        SplitAxis::Vertical => "vertical",
        SplitAxis::Horizontal => "horizontal",
    }
}

/// Read settings. A missing file yields defaults silently; bad keys yield defaults plus a warning.
/// Never writes.
pub fn load(path: &Path) -> (Settings, Option<String>) {
    let mut settings = Settings::default();
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (settings, None),
        Err(e) => return (settings, Some(format!("cannot read settings: {e}"))),
    };
    let doc = match text.parse::<DocumentMut>() {
        Ok(d) => d,
        Err(e) => {
            return (
                settings,
                Some(format!(
                    "settings.toml is not valid TOML, using defaults: {e}"
                )),
            );
        }
    };
    let mut bad: Vec<&str> = Vec::new();
    if let Some(item) = doc.get("theme") {
        match item.as_str() {
            Some("system") => settings.theme = ThemeMode::System,
            Some("light") => settings.theme = ThemeMode::Light,
            Some("dark") => settings.theme = ThemeMode::Dark,
            _ => bad.push("theme"),
        }
    }
    if let Some(item) = doc.get("split") {
        match item.as_str() {
            Some("vertical") => settings.split = SplitAxis::Vertical,
            Some("horizontal") => settings.split = SplitAxis::Horizontal,
            _ => bad.push("split"),
        }
    }
    if let Some(item) = doc.get("history_bodies") {
        match item.as_bool() {
            Some(b) => settings.history_bodies = b,
            None => bad.push("history_bodies"),
        }
    }
    if let Some(item) = doc.get("open_collections") {
        match item.as_array().map(|a| {
            a.iter()
                .map(|v| v.as_str().map(PathBuf::from))
                .collect::<Option<Vec<_>>>()
        }) {
            Some(Some(v)) => settings.open_collections = v,
            _ => bad.push("open_collections"),
        }
    }
    if let Some(item) = doc.get("recent_collections") {
        match item.as_array().map(|a| {
            a.iter()
                .map(|v| v.as_str().map(PathBuf::from))
                .collect::<Option<Vec<_>>>()
        }) {
            Some(Some(v)) => {
                for p in v {
                    if !settings.recent_collections.contains(&p)
                        && settings.recent_collections.len() < RECENT_LIMIT
                    {
                        settings.recent_collections.push(p);
                    }
                }
            }
            _ => bad.push("recent_collections"),
        }
    }
    if let Some(item) = doc.get("confirm_send") {
        match item.as_array() {
            Some(a) => {
                for v in a.iter() {
                    match v.as_str().and_then(GuardKey::decode) {
                        Some(k) => {
                            settings.confirm_send.insert(k);
                        }
                        None => {
                            if !bad.contains(&"confirm_send") {
                                bad.push("confirm_send");
                            }
                        }
                    }
                }
            }
            None => bad.push("confirm_send"),
        }
    }
    if let Some(item) = doc.get("active_collection") {
        match item.as_str() {
            Some(p) => settings.active_collection = Some(PathBuf::from(p)),
            None => bad.push("active_collection"),
        }
    }
    for (key, slot) in [
        ("pretty_limit", &mut settings.pretty_limit),
        ("body_memory_limit", &mut settings.body_memory_limit),
    ] {
        if let Some(item) = doc.get(key) {
            match item.as_integer().and_then(|n| u64::try_from(n).ok()) {
                Some(n) => *slot = n,
                None => bad.push(key),
            }
        }
    }
    if let Some(tls) = doc.get("tls") {
        if let Some(t) = tls.as_table_like() {
            if let Some(item) = t.get("system_trust") {
                match item.as_bool() {
                    Some(b) => settings.system_trust = b,
                    None => bad.push("tls.system_trust"),
                }
            }
            if let Some(item) = t.get("ca_bundle") {
                match item.as_str() {
                    Some(p) if Path::new(p).is_absolute() => {
                        settings.ca_bundle = Some(PathBuf::from(p));
                    }
                    Some(_) => {
                        tracing::warn!("settings: tls.ca_bundle is not an absolute path; ignored");
                    }
                    None => bad.push("tls.ca_bundle"),
                }
            }
        } else {
            bad.push("tls");
        }
    }
    let warning = (!bad.is_empty()).then(|| {
        format!(
            "invalid value for setting(s): {}; using defaults",
            bad.join(", ")
        )
    });
    (settings, warning)
}

fn set_if_differs(
    doc: &mut DocumentMut,
    key: &str,
    new: Item,
    is_default: bool,
    same: impl Fn(&Item) -> bool,
) {
    match doc.get(key) {
        Some(existing) if same(existing) => {}
        Some(existing) => {
            // Keep the original line's decor (spacing, trailing comment).
            let decor = existing.as_value().map(|v| v.decor().clone());
            doc[key] = new;
            if let (Some(d), Some(v)) = (decor, doc[key].as_value_mut()) {
                *v.decor_mut() = d;
            }
        }
        // An absent key already means the default; do not materialise it.
        None if is_default => {}
        None => doc[key] = new,
    }
}

/// Write settings, editing the existing file in place so comments and unknown keys survive.
pub fn save(path: &Path, settings: &Settings) -> anyhow::Result<()> {
    let mut doc = match std::fs::read_to_string(path) {
        Ok(t) => t.parse::<DocumentMut>()?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => DocumentMut::new(),
        Err(e) => return Err(e.into()),
    };
    let d = Settings::default();
    set_if_differs(
        &mut doc,
        "theme",
        value(theme_str(settings.theme)),
        settings.theme == d.theme,
        |i| i.as_str() == Some(theme_str(settings.theme)),
    );
    set_if_differs(
        &mut doc,
        "split",
        value(split_str(settings.split)),
        settings.split == d.split,
        |i| i.as_str() == Some(split_str(settings.split)),
    );
    set_if_differs(
        &mut doc,
        "history_bodies",
        value(settings.history_bodies),
        settings.history_bodies == d.history_bodies,
        |i| i.as_bool() == Some(settings.history_bodies),
    );
    let paths: Vec<String> = settings
        .open_collections
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let same_paths = |i: &Item| {
        i.as_array().is_some_and(|a| {
            a.len() == paths.len()
                && a.iter()
                    .zip(&paths)
                    .all(|(v, p)| v.as_str() == Some(p.as_str()))
        })
    };
    set_if_differs(
        &mut doc,
        "open_collections",
        value(
            paths
                .iter()
                .map(String::as_str)
                .collect::<toml_edit::Array>(),
        ),
        paths.is_empty(),
        same_paths,
    );
    if paths.is_empty() && doc.get("open_collections").is_some() {
        doc.remove("open_collections");
    }
    let recent: Vec<String> = settings
        .recent_collections
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    if recent.is_empty() {
        doc.remove("recent_collections");
    } else {
        set_if_differs(
            &mut doc,
            "recent_collections",
            value(
                recent
                    .iter()
                    .map(String::as_str)
                    .collect::<toml_edit::Array>(),
            ),
            false,
            |i| {
                i.as_array().is_some_and(|a| {
                    a.len() == recent.len()
                        && a.iter()
                            .zip(&recent)
                            .all(|(v, r)| v.as_str() == Some(r.as_str()))
                })
            },
        );
    }
    let guards: Vec<String> = settings.confirm_send.iter().map(GuardKey::encode).collect();
    if guards.is_empty() {
        doc.remove("confirm_send");
    } else {
        set_if_differs(
            &mut doc,
            "confirm_send",
            value(
                guards
                    .iter()
                    .map(String::as_str)
                    .collect::<toml_edit::Array>(),
            ),
            false,
            |i| {
                i.as_array().is_some_and(|a| {
                    a.len() == guards.len()
                        && a.iter()
                            .zip(&guards)
                            .all(|(v, g)| v.as_str() == Some(g.as_str()))
                })
            },
        );
    }
    let active = settings
        .active_collection
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned());
    match &active {
        Some(a) => set_if_differs(
            &mut doc,
            "active_collection",
            value(a.as_str()),
            false,
            |i| i.as_str() == Some(a.as_str()),
        ),
        None => {
            doc.remove("active_collection");
        }
    }
    for (key, n, default) in [
        ("pretty_limit", settings.pretty_limit, d.pretty_limit),
        (
            "body_memory_limit",
            settings.body_memory_limit,
            d.body_memory_limit,
        ),
    ] {
        let is_default = n == default;
        let n = i64::try_from(n).unwrap_or(i64::MAX);
        set_if_differs(&mut doc, key, value(n), is_default, |i| {
            i.as_integer() == Some(n)
        });
    }
    save_tls(&mut doc, settings);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    wisp_storage::fs::atomic_write(path, doc.to_string().as_bytes())?;
    Ok(())
}

/// Replace a key's value, keeping the old line's decor (spacing, trailing comment).
fn set_keep_decor(t: &mut dyn toml_edit::TableLike, key: &str, new: Item) {
    let decor = t
        .get(key)
        .and_then(|i| i.as_value())
        .map(|v| v.decor().clone());
    match t.get_mut(key) {
        Some(item) => *item = new,
        None => {
            t.insert(key, new);
        }
    }
    if let (Some(d), Some(v)) = (decor, t.get_mut(key).and_then(|i| i.as_value_mut())) {
        *v.decor_mut() = d;
    }
}

/// Write `[tls]`, leaving other keys in the table alone and removing the table when it
/// ends up empty.
fn save_tls(doc: &mut DocumentMut, settings: &Settings) {
    let has_table = doc.get("tls").is_some_and(|t| t.as_table_like().is_some());
    let needed = !settings.system_trust || settings.ca_bundle.is_some();
    if !has_table {
        if !needed {
            return;
        }
        doc["tls"] = toml_edit::table();
    }
    let Some(t) = doc["tls"].as_table_like_mut() else {
        return;
    };
    // An explicit `system_trust = true` is the default; keep it (and its comment) as is.
    let trust_is = |t: &dyn toml_edit::TableLike, want: bool| {
        t.get("system_trust")
            .and_then(|i| i.as_bool())
            .is_some_and(|b| b == want)
    };
    if settings.system_trust {
        if t.contains_key("system_trust") && !trust_is(t, true) {
            set_keep_decor(t, "system_trust", value(true));
        }
    } else if !trust_is(t, false) {
        set_keep_decor(t, "system_trust", value(false));
    }
    match &settings.ca_bundle {
        Some(p) => {
            let s = p.to_string_lossy();
            let same = t
                .get("ca_bundle")
                .and_then(|i| i.as_str())
                .is_some_and(|e| e == s.as_ref());
            if !same {
                set_keep_decor(t, "ca_bundle", value(s.as_ref()));
            }
        }
        None => {
            t.remove("ca_bundle");
        }
    }
    if t.is_empty() {
        doc.remove("tls");
    }
}

/// The collections to open at startup.
#[derive(Debug, PartialEq, Eq)]
pub struct Restore {
    pub open: Vec<PathBuf>,
    pub active: Option<PathBuf>,
    /// Remembered paths that no longer exist.
    pub dropped: Vec<PathBuf>,
}

/// Combine the remembered list with an argv path. Missing remembered paths are dropped; an
/// argv path is added (if new) and made active. `exists` is the filesystem check.
pub fn plan_restore(
    open: &[PathBuf],
    active: Option<&Path>,
    argv: Option<PathBuf>,
    exists: impl Fn(&Path) -> bool,
) -> Restore {
    let mut kept = Vec::new();
    let mut dropped = Vec::new();
    for p in open {
        if kept.contains(p) {
            continue;
        }
        if exists(p) {
            kept.push(p.clone());
        } else {
            dropped.push(p.clone());
        }
    }
    let mut active = active
        .filter(|a| kept.iter().any(|k| k == a))
        .map(Path::to_path_buf);
    if let Some(a) = argv {
        if !kept.contains(&a) {
            kept.push(a.clone());
        }
        active = Some(a);
    }
    if active.is_none() {
        active = kept.first().cloned();
    }
    Restore {
        open: kept,
        active,
        dropped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wisp-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn tls_settings_default() {
        let d = dir("tls-default");
        let (s, w) = load(&d.join("settings.toml"));
        assert!(w.is_none());
        assert!(s.system_trust);
        assert_eq!(s.ca_bundle, None);
    }

    #[test]
    fn tls_settings_round_trip_keeps_other_keys() {
        let d = dir("tls-rt");
        let p = d.join("settings.toml");
        std::fs::write(&p, "# note\ntheme = \"dark\"\n[tls]\nother = 1\n").unwrap();
        let (mut s, _) = load(&p);
        s.system_trust = false;
        let ca = d.join("ca.pem");
        s.ca_bundle = Some(ca.clone());
        save(&p, &s).unwrap();
        let (r, w) = load(&p);
        assert!(w.is_none());
        assert!(!r.system_trust);
        assert_eq!(r.ca_bundle, Some(ca));
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("# note") && text.contains("other = 1"));
        s.system_trust = true;
        s.ca_bundle = None;
        save(&p, &s).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("other = 1") && !text.contains("ca_bundle"));
        assert!(load(&p).0.system_trust);
    }

    #[test]
    fn tls_settings_relative_or_empty_path_ignored() {
        let d = dir("tls-rel");
        let p = d.join("settings.toml");
        for v in ["certs/ca.pem", ""] {
            std::fs::write(&p, format!("[tls]\nca_bundle = \"{v}\"\n")).unwrap();
            let (s, w) = load(&p);
            assert_eq!(s.ca_bundle, None);
            assert!(w.is_none());
        }
    }

    #[test]
    fn location_prefers_portable_then_config_dir_then_none() {
        let e = Path::new("/x");
        assert_eq!(
            location(e, true, None, None),
            Some(PathBuf::from("/x/settings.toml"))
        );
        assert_eq!(
            location(e, false, Some(Path::new("/c")), None),
            Some(PathBuf::from("/c/wisp/settings.toml"))
        );
        assert_eq!(location(e, false, None, None), None);
    }

    #[test]
    fn absolute_override_beats_portable_and_config_dir() {
        let e = Path::new("/exe");
        // `/over` has no drive letter, so it is not absolute on Windows.
        let over = std::env::temp_dir().join("over");
        let o = Some(over.as_path());
        let want = Some(over.join("settings.toml"));
        assert_eq!(location(e, true, Some(Path::new("/c")), o), want);
        assert_eq!(location(e, false, Some(Path::new("/c")), o), want);
        assert_eq!(location(e, false, None, o), want);
    }

    #[test]
    fn relative_or_empty_override_is_ignored() {
        let e = Path::new("/exe");
        for o in ["rel/dir", ""] {
            let o = Some(Path::new(o));
            assert_eq!(
                location(e, true, None, o),
                Some(PathBuf::from("/exe").join("settings.toml"))
            );
            assert_eq!(
                location(e, false, Some(Path::new("/c")), o),
                Some(PathBuf::from("/c").join("wisp").join("settings.toml"))
            );
            assert_eq!(location(e, false, None, o), None);
        }
    }

    #[test]
    fn missing_file_defaults_no_write() {
        let p = dir("missing").join("settings.toml");
        let (s, w) = load(&p);
        assert_eq!(s, Settings::default());
        assert!(w.is_none());
        assert!(!p.exists());
    }

    #[test]
    fn bad_toml_warns() {
        let p = dir("badtoml").join("settings.toml");
        std::fs::write(&p, "theme = [").unwrap();
        let (s, w) = load(&p);
        assert_eq!(s, Settings::default());
        assert!(w.unwrap().contains("TOML"));
    }

    #[test]
    fn bad_value_keeps_valid_keys() {
        let p = dir("badval").join("settings.toml");
        std::fs::write(&p, "theme = \"purple\"\nsplit = \"horizontal\"\npretty_limit = -5\nbody_memory_limit = 7\n")
            .unwrap();
        let (s, w) = load(&p);
        let w = w.unwrap();
        assert!(w.contains("theme") && w.contains("pretty_limit"));
        assert!(!w.contains("split") && !w.contains("body_memory_limit"));
        assert_eq!(s.theme, ThemeMode::System);
        assert_eq!(s.split, SplitAxis::Horizontal);
        assert_eq!(s.pretty_limit, Settings::default().pretty_limit);
        assert_eq!(s.body_memory_limit, 7);
    }

    #[test]
    fn bad_split_and_non_integer_and_out_of_range_values_warn() {
        let p = dir("badmore").join("settings.toml");
        std::fs::write(&p, "split = \"diagonal\"\nbody_memory_limit = \"big\"\npretty_limit = 9223372036854775807\n").unwrap();
        let (s, w) = load(&p);
        let w = w.unwrap();
        assert!(w.contains("split") && w.contains("body_memory_limit"));
        assert!(!w.contains("pretty_limit"));
        assert_eq!(s.split, Settings::default().split);
        assert_eq!(s.body_memory_limit, Settings::default().body_memory_limit);
        let p2 = dir("badrange").join("settings.toml");
        std::fs::write(&p2, "pretty_limit = -1\n").unwrap();
        assert!(load(&p2).1.unwrap().contains("pretty_limit"));
    }

    #[test]
    fn unparsable_file_is_left_untouched() {
        let p = dir("unparsable").join("settings.toml");
        let before = "# my notes\ntheme = \"dark\nextra = \"keep\"\n";
        std::fs::write(&p, before).unwrap();
        assert!(save(&p, &Settings::default()).is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), before);
    }

    #[test]
    fn non_utf8_file_is_left_untouched() {
        let p = dir("nonutf8").join("settings.toml");
        let before = [0xff, 0xfe, b'a', b'\n'];
        std::fs::write(&p, before).unwrap();
        assert!(save(&p, &Settings::default()).is_err());
        assert_eq!(std::fs::read(&p).unwrap(), before);
    }

    #[test]
    fn save_creates_dirs_and_roundtrips() {
        let p = dir("create").join("a").join("b").join("settings.toml");
        let s = Settings {
            theme: ThemeMode::Dark,
            ..Settings::default()
        };
        save(&p, &s).unwrap();
        assert_eq!(load(&p), (s, None));
    }

    #[test]
    fn save_preserves_comments_and_unknown_keys() {
        let p = dir("preserve").join("settings.toml");
        let before = "# my settings\ntheme = \"system\" # follow os\nextra = \"keep\"\nsplit = \"vertical\"\npretty_limit = 100\nbody_memory_limit = 200\n";
        std::fs::write(&p, before).unwrap();
        let s = Settings {
            theme: ThemeMode::Dark,
            split: SplitAxis::Vertical,
            pretty_limit: 100,
            body_memory_limit: 200,
            history_bodies: true,
            open_collections: Vec::new(),
            active_collection: None,
            confirm_send: Default::default(),
            system_trust: true,
            ca_bundle: None,
            recent_collections: Vec::new(),
        };
        save(&p, &s).unwrap();
        let after = std::fs::read_to_string(&p).unwrap();
        assert_eq!(after, before.replace("\"system\"", "\"dark\""));
    }

    #[test]
    fn save_without_file_writes_only_changed_keys() {
        let p = dir("onlytheme").join("settings.toml");
        let s = Settings {
            theme: ThemeMode::Dark,
            ..Settings::default()
        };
        save(&p, &s).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "theme = \"dark\"\n");
    }

    /// Absolute CA paths on every OS (forward slashes keep TOML basic strings valid).
    fn abs_pems(d: &Path) -> (String, String) {
        let f = |n: &str| d.join(n).to_string_lossy().replace('\\', "/");
        (f("ca.pem"), f("new.pem"))
    }

    #[test]
    fn save_tls_keeps_comments_when_unchanged_or_changed() {
        let d = dir("tls-decor");
        let p = d.join("settings.toml");
        let (old, new) = abs_pems(&d);
        let before =
            format!("[tls]\nca_bundle = \"{old}\"  # work CA\nsystem_trust = true  # keep\n");
        std::fs::write(&p, &before).unwrap();
        let mut s = load(&p).0;
        s.theme = ThemeMode::Dark;
        save(&p, &s).unwrap();
        let after = std::fs::read_to_string(&p).unwrap();
        assert!(
            after.contains(&format!("ca_bundle = \"{old}\"  # work CA")),
            "{after}"
        );
        assert!(after.contains("system_trust = true  # keep"), "{after}");
        s.ca_bundle = Some(PathBuf::from(&new));
        save(&p, &s).unwrap();
        let after = std::fs::read_to_string(&p).unwrap();
        assert!(
            after.contains(&format!("ca_bundle = \"{new}\"  # work CA")),
            "{after}"
        );
    }

    #[test]
    fn save_tls_change_keeps_comment_line_and_spacing() {
        let d = dir("tls-decor2");
        let p = d.join("settings.toml");
        let (old, new) = abs_pems(&d);
        std::fs::write(
            &p,
            format!("[tls]\n# my work CA\n  ca_bundle   = \"{old}\"  # c\n"),
        )
        .unwrap();
        let mut s = load(&p).0;
        s.ca_bundle = Some(PathBuf::from(&new));
        save(&p, &s).unwrap();
        let after = std::fs::read_to_string(&p).unwrap();
        assert!(after.contains("# my work CA\n"), "{after}");
        assert!(
            after.contains(&format!("  ca_bundle   = \"{new}\"  # c")),
            "{after}"
        );
    }

    #[test]
    fn save_tls_system_trust_back_on_keeps_comment() {
        let p = dir("tls-decor3").join("settings.toml");
        std::fs::write(&p, "[tls]\nsystem_trust = false  # off for proxy\n").unwrap();
        let mut s = load(&p).0;
        s.system_trust = true;
        save(&p, &s).unwrap();
        let after = std::fs::read_to_string(&p).unwrap();
        assert!(
            after.contains("system_trust = true  # off for proxy"),
            "{after}"
        );
        assert!(load(&p).0.system_trust);
    }

    #[test]
    fn history_bodies_defaults_to_true_when_absent() {
        let p = dir("hb-absent").join("settings.toml");
        std::fs::write(&p, "theme = \"dark\"\n").unwrap();
        assert!(load(&p).0.history_bodies);
    }

    #[test]
    fn history_bodies_roundtrips_keeping_comments_and_other_keys() {
        let p = dir("hb-roundtrip").join("settings.toml");
        let before = "# mine\ntheme = \"dark\" # keep\nextra = 1\n";
        std::fs::write(&p, before).unwrap();
        let s = Settings {
            theme: ThemeMode::Dark,
            history_bodies: false,
            ..Settings::default()
        };
        save(&p, &s).unwrap();
        let after = std::fs::read_to_string(&p).unwrap();
        assert_eq!(after, format!("{before}history_bodies = false\n"));
        assert_eq!(load(&p), (s, None));
        // Back to the default flips the written key rather than dropping the file's lines.
        save(
            &p,
            &Settings {
                theme: ThemeMode::Dark,
                ..Settings::default()
            },
        )
        .unwrap();
        assert!(load(&p).0.history_bodies);
    }

    #[test]
    fn history_bodies_non_bool_warns_and_defaults() {
        let p = dir("hb-bad").join("settings.toml");
        std::fs::write(&p, "history_bodies = \"no\"\n").unwrap();
        let (s, w) = load(&p);
        assert!(s.history_bodies);
        assert!(w.unwrap().contains("history_bodies"));
    }

    fn key(id: &str, env: &str) -> GuardKey {
        GuardKey {
            collection_id: id.into(),
            environment: env.into(),
        }
    }

    #[test]
    fn confirm_send_roundtrips_and_is_absent_when_empty() {
        let f = dir("guard").join("settings.toml");
        let mut s = Settings::default();
        s.confirm_send.insert(key("c1", "prod"));
        s.confirm_send.insert(key("c1", "a:b"));
        save(&f, &s).unwrap();
        assert!(
            std::fs::read_to_string(&f)
                .unwrap()
                .contains("confirm_send")
        );
        assert_eq!(load(&f), (s.clone(), None));
        s.confirm_send.clear();
        save(&f, &s).unwrap();
        assert!(
            !std::fs::read_to_string(&f)
                .unwrap()
                .contains("confirm_send")
        );
    }

    #[test]
    fn confirm_send_drops_malformed_entries_with_notice() {
        let f = dir("guard-bad").join("settings.toml");
        std::fs::write(
            &f,
            "confirm_send = [\"nocolon\", \":env\", \"id:\", \"ok:dev\"]\n",
        )
        .unwrap();
        let (s, w) = load(&f);
        assert_eq!(s.confirm_send, BTreeSet::from([key("ok", "dev")]));
        assert!(w.unwrap().contains("confirm_send"));
    }

    #[test]
    fn collections_roundtrip_keeping_comments_and_other_keys() {
        let d = dir("colls");
        let f = d.join("settings.toml");
        std::fs::write(&f, "# mine\ntheme = \"dark\" # keep\nextra = 1\n").unwrap();
        let (mut s, _) = load(&f);
        s.open_collections = vec!["/a".into(), "/b".into()];
        s.active_collection = Some("/b".into());
        save(&f, &s).unwrap();
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.contains("# mine") && text.contains("# keep") && text.contains("extra = 1"));
        let (back, warn) = load(&f);
        assert_eq!(warn, None);
        assert_eq!(back.open_collections, s.open_collections);
        assert_eq!(back.active_collection, s.active_collection);
        s.open_collections.clear();
        s.active_collection = None;
        save(&f, &s).unwrap();
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(!text.contains("open_collections") && !text.contains("active_collection"));
        assert!(text.contains("extra = 1"));
    }

    #[test]
    fn recent_collections_absent_loads_empty_and_roundtrips() {
        let d = dir("recent");
        let f = d.join("settings.toml");
        std::fs::write(&f, "# mine\ntheme = \"dark\" # keep\n").unwrap();
        let (mut s, w) = load(&f);
        assert_eq!((w, s.recent_collections.is_empty()), (None, true));
        s.recent_collections = vec!["/a".into(), "/b".into()];
        save(&f, &s).unwrap();
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.contains("# mine") && text.contains("# keep"));
        assert_eq!(load(&f).0.recent_collections, s.recent_collections);
        s.recent_collections.clear();
        save(&f, &s).unwrap();
        assert!(
            !std::fs::read_to_string(&f)
                .unwrap()
                .contains("recent_collections")
        );
    }

    #[test]
    fn push_recent_fronts_dedupes_and_caps() {
        let mut r: Vec<PathBuf> = Vec::new();
        for i in 0..12 {
            push_recent(&mut r, Path::new(&format!("/c{i}")));
        }
        assert_eq!(r.len(), RECENT_LIMIT);
        assert_eq!(r[0], PathBuf::from("/c11"));
        push_recent(&mut r, Path::new("/c5"));
        assert_eq!(r[0], PathBuf::from("/c5"));
        assert_eq!(r.iter().filter(|p| *p == Path::new("/c5")).count(), 1);
        assert_eq!(r.len(), RECENT_LIMIT);
    }

    #[test]
    fn collections_restore_drops_missing_paths_once_and_argv_becomes_active() {
        let open: Vec<PathBuf> = vec!["/a".into(), "/gone".into(), "/b".into()];
        let r = plan_restore(&open, Some(Path::new("/b")), None, |p| {
            p != Path::new("/gone")
        });
        assert_eq!(r.open, vec![PathBuf::from("/a"), "/b".into()]);
        assert_eq!(r.active, Some("/b".into()));
        assert_eq!(r.dropped, vec![PathBuf::from("/gone")]);
        let r = plan_restore(&open, Some(Path::new("/b")), Some("/c".into()), |p| {
            p != Path::new("/gone")
        });
        assert_eq!(r.open.last(), Some(&PathBuf::from("/c")));
        assert_eq!(r.active, Some("/c".into()));
        // An active path that was dropped falls back to the first open one.
        let r = plan_restore(&open, Some(Path::new("/gone")), None, |p| {
            p != Path::new("/gone")
        });
        assert_eq!(r.active, Some("/a".into()));
    }
}
