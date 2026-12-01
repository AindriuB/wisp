//! Environment and secrets files.
//!
//! Plain vars live in `environments/<name>.toml`, secret vars in
//! `environments/<name>.secrets.toml`; both use a `[vars]` table.

use std::path::{Path, PathBuf};

use wisp_core::request::Environment;

use crate::{StorageError, codec, fs};

pub(crate) const DIR: &str = "environments";
const SECRETS_SUFFIX: &str = ".secrets.toml";
const IGNORE_LINE: &str = "*.secrets.toml";
/// Per-machine binding marker inside `environments/`; git-ignored, never committed.
pub(crate) const MARKER_FILE: &str = ".wisp-binding";

pub(crate) fn plain_path(root: &Path, name: &str) -> PathBuf {
    root.join(DIR).join(format!("{name}.toml"))
}

pub(crate) fn secrets_path(root: &Path, name: &str) -> PathBuf {
    root.join(DIR).join(format!("{name}{SECRETS_SUFFIX}"))
}

fn valid_name(name: &str) -> bool {
    let chars_ok = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if name.is_empty() || !chars_ok || name.starts_with('.') || name.ends_with('.') {
        return false;
    }
    if name.contains("..") || name.to_ascii_lowercase().ends_with(".secrets") {
        return false;
    }
    !crate::fs::is_reserved_device_name(name)
}

pub(crate) fn check_name(root: &Path, name: &str) -> Result<(), StorageError> {
    if !valid_name(name) {
        return Err(StorageError::Invalid {
            path: root.join(DIR),
            key: "name".into(),
            message: "invalid environment name".into(),
        });
    }
    Ok(())
}

/// Refuse a plain `<name>.toml` that is itself a symlink or not a regular file
/// (it could alias a sibling secrets file or a file outside the collection).
/// `Ok(false)` when absent. A symlinked `environments/` directory is the
/// binding check's concern, not this one.
pub(crate) fn check_plain_file(pp: &Path) -> Result<bool, StorageError> {
    match std::fs::symlink_metadata(pp) {
        Ok(m) if m.is_file() => Ok(true),
        Ok(_) => Err(StorageError::Invalid {
            path: pp.to_path_buf(),
            key: "path".into(),
            message: "environment file must be a regular file, not a symbolic link".into(),
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(io(pp, e)),
    }
}

/// Read `<name>.toml` after [`check_plain_file`]. A missing file is `Io(NotFound)`.
pub(crate) fn read_plain_text(_root: &Path, pp: &Path) -> Result<String, StorageError> {
    if check_plain_file(pp)? {
        Ok(fs::read_to_string(pp)?)
    } else {
        Err(io(pp, std::io::ErrorKind::NotFound.into()))
    }
}

pub(crate) fn io(path: &Path, source: std::io::Error) -> StorageError {
    StorageError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Names of the environments under `environments/`, sorted.
pub fn list_environments(root: &Path) -> Result<Vec<String>, StorageError> {
    let dir = root.join(DIR);
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io(&dir, e)),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| io(&dir, e))?;
        let file = entry.file_name().to_string_lossy().into_owned();
        if file.ends_with(SECRETS_SUFFIX) || file.starts_with('.') {
            continue;
        }
        // `DirEntry::metadata` does not follow links; `std::fs::metadata` does.
        let is_file = match std::fs::metadata(entry.path()) {
            Ok(m) => m.is_file(),
            Err(e) => {
                tracing::warn!(file = %file, error = %e, "skipping environment entry: cannot read metadata");
                continue;
            }
        };
        if let Some(name) = file.strip_suffix(".toml")
            && is_file
            && valid_name(name)
        {
            names.push(name.to_string());
        }
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
type TestHook = Box<dyn Fn(&str)>;

#[cfg(test)]
thread_local! {
    static TEST_HOOK: std::cell::RefCell<Option<TestHook>> =
        const { std::cell::RefCell::new(None) };
}

/// Test hook: run the installed closure, if any, at the named point between a
/// check and the use of its result. Lets a test swap a path in at exactly that
/// moment.
#[cfg(test)]
pub(crate) fn test_point(stage: &str) {
    TEST_HOOK.with(|h| {
        if let Some(f) = h.borrow().as_ref() {
            f(stage);
        }
    });
}

#[cfg(not(test))]
pub(crate) fn test_point(_stage: &str) {}

/// Install (or with `None` clear) the [`test_point`] closure on this thread.
#[cfg(all(test, unix))]
pub(crate) fn set_test_hook(f: Option<TestHook>) {
    TEST_HOOK.with(|h| *h.borrow_mut() = f);
}

/// `O_NONBLOCK` for the platforms the unix build supports.
#[cfg(unix)]
const fn libc_o_nonblock() -> i32 {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        0o4000
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        0x0004
    }
}

/// Open `path` for reading without following a final symlink. The path is
/// lstat-ed, opened, then the handle is compared with a second lstat (same
/// device and inode on unix), so a link swapped in at any point is refused.
pub(crate) fn open_nofollow(path: &Path) -> Result<std::fs::File, StorageError> {
    let refuse = || StorageError::Invalid {
        path: path.to_path_buf(),
        key: "path".into(),
        message: "must be a regular file, not a symbolic link".into(),
    };
    let regular = |m: &std::fs::Metadata| m.is_file() && !m.file_type().is_symlink();
    let before = std::fs::symlink_metadata(path).map_err(|e| io(path, e))?;
    if !regular(&before) {
        return Err(refuse());
    }
    test_point("open:after-lstat");
    let mut open = std::fs::OpenOptions::new();
    open.read(true);
    #[cfg(unix)]
    {
        // Never block opening a FIFO swapped in after the lstat.
        use std::os::unix::fs::OpenOptionsExt;
        open.custom_flags(libc_o_nonblock());
    }
    let f = open.open(path).map_err(|e| io(path, e))?;
    let held = f.metadata().map_err(|e| io(path, e))?;
    test_point("open:after-open");
    let after = std::fs::symlink_metadata(path).map_err(|e| io(path, e))?;
    if !regular(&after) || !held.is_file() {
        return Err(refuse());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if held.dev() != after.dev() || held.ino() != after.ino() {
            return Err(refuse());
        }
    }
    Ok(f)
}

/// Read a whole UTF-8 file through [`open_nofollow`].
pub(crate) fn read_nofollow(path: &Path) -> Result<String, StorageError> {
    use std::io::Read;
    let mut text = String::new();
    open_nofollow(path)?
        .read_to_string(&mut text)
        .map_err(|e| io(path, e))?;
    Ok(text)
}

/// Write `bytes` to a fresh temp file beside `path` (mode `0600` on unix for a
/// new file; an existing file keeps its mode), then rename it over `path`. A
/// final symlink at `path` is refused, checked
/// again just before the rename, and is never followed: the rename replaces
/// the name, not what it points to.
pub(crate) fn write_nofollow(path: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    write_impl(path, bytes, true)
}

/// [`write_nofollow`] for secrets files: the result is always mode `0600`.
pub(crate) fn write_secret_nofollow(path: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    write_impl(path, bytes, false)
}

fn write_impl(
    path: &Path,
    bytes: &[u8],
    #[allow(unused_variables)] keep_mode: bool,
) -> Result<(), StorageError> {
    use std::io::Write;
    let refuse_link = || -> Result<(), StorageError> {
        match std::fs::symlink_metadata(path) {
            Ok(m) if m.file_type().is_symlink() || !m.is_file() => Err(StorageError::Invalid {
                path: path.to_path_buf(),
                key: "path".into(),
                message: "must be a regular file, not a symbolic link".into(),
            }),
            Ok(_) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io(path, e)),
        }
    };
    refuse_link()?;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut made = None;
    for n in 0..100u32 {
        let tmp = dir.join(format!("{}{name}.nf{n}", crate::TEMP_PREFIX));
        match opts.open(&tmp) {
            Ok(f) => {
                made = Some((tmp, f));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(io(&tmp, e)),
        }
    }
    let Some((tmp, mut f)) = made else {
        return Err(io(
            path,
            std::io::Error::other("no temp file name available"),
        ));
    };
    // Replacing an existing file keeps its mode; only a new file gets 0600.
    #[cfg(unix)]
    let existing_mode = std::fs::symlink_metadata(path)
        .ok()
        .filter(|_| keep_mode)
        .map(|m| {
            use std::os::unix::fs::PermissionsExt;
            m.permissions().mode() & 0o7777
        });
    let r = f.write_all(bytes).map_err(|e| io(&tmp, e));
    #[cfg(unix)]
    let r = r.and_then(|()| match existing_mode {
        Some(mode) => {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(mode))
                .map_err(|e| io(&tmp, e))
        }
        None => Ok(()),
    });
    let r = r
        .and_then(|()| {
            drop(f);
            test_point("write:before-rename");
            refuse_link()
        })
        .and_then(|()| std::fs::rename(&tmp, path).map_err(|e| io(path, e)));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// Read the `[vars]` table of `path` without following a final symlink.
pub(crate) fn load_vars_nofollow(
    path: &Path,
) -> Result<Vec<wisp_core::request::Var>, StorageError> {
    let text = read_nofollow(path)?;
    let doc = codec::parse(path, &text)?;
    codec::read_vars(doc.as_table(), "vars", path)
}

/// Read `<name>.secrets.toml` after the confinement check: a symlinked or
/// non-regular file is refused before it is opened; a missing file is empty.
pub(crate) fn load_secrets_file(
    root: &Path,
    sp: &Path,
) -> Result<Vec<wisp_core::request::Var>, StorageError> {
    if fs::confined_regular_file(root, sp, "secrets file")? {
        load_vars_nofollow(sp)
    } else {
        Ok(Vec::new())
    }
}

/// The variable names in `<name>.secrets.toml`, read only after the
/// confinement check. Empty when the file is missing, refused or unreadable.
/// Values are never returned.
pub fn secrets_file_names(root: &Path, name: &str) -> Vec<String> {
    load_secrets_file(root, &secrets_path(root, name))
        .map(|v| v.into_iter().map(|v| v.name).collect())
        .unwrap_or_default()
}

/// The committed `suggest_confirm` hint in `<env>.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuggestConfirm {
    /// Absent or `false`.
    No,
    /// `true`.
    Yes,
    /// Present with any other type. Never an error.
    Malformed,
}

pub(crate) fn read_suggest_confirm(doc: &toml_edit::DocumentMut) -> SuggestConfirm {
    match doc.get("suggest_confirm") {
        None => SuggestConfirm::No,
        Some(item) => match item.as_bool() {
            Some(true) => SuggestConfirm::Yes,
            Some(false) => SuggestConfirm::No,
            None => SuggestConfirm::Malformed,
        },
    }
}

/// Longest unknown store-kind string kept in [`SecretsMode::Unknown`].
const UNKNOWN_KIND_CAP: usize = 64;

/// Which store an environment says holds its secrets. Info-only: unlike the
/// loader's mode it can describe a kind written by a newer Wisp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretsMode {
    File,
    Store(crate::vault::StoreKind),
    /// An unrecognised `secrets = "<kind>"`, capped at 64 bytes.
    Unknown(String),
}

/// A value-free description of an environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentInfo {
    pub name: String,
    pub store: SecretsMode,
    pub var_names: Vec<String>,
    pub secret_names: Vec<String>,
    pub suggest_confirm: SuggestConfirm,
}

/// Describe an environment without opening a secret store or returning a
/// value. In store mode the secret names come from `secret_names`; in file
/// mode from the keys of the secrets file.
pub fn environment_info(root: &Path, name: &str) -> Result<EnvironmentInfo, StorageError> {
    use crate::vault::Mode;
    check_name(root, name)?;
    let pp = plain_path(root, name);
    let doc = codec::parse(&pp, &read_plain_text(root, &pp)?)?;
    let vars = codec::read_vars(doc.as_table(), "vars", &pp)?;
    let (store, secret_names) = match crate::vault::read_mode(&doc, &pp)? {
        Mode::File => (
            SecretsMode::File,
            load_secrets_file(root, &secrets_path(root, name))?
                .into_iter()
                .map(|v| v.name)
                .collect(),
        ),
        Mode::Store(k) => (SecretsMode::Store(k), crate::vault::read_names(&doc, &pp)?),
        Mode::Unknown(mut s) => {
            let mut end = s.len().min(UNKNOWN_KIND_CAP);
            while !s.is_char_boundary(end) {
                end -= 1;
            }
            s.truncate(end);
            (
                SecretsMode::Unknown(s),
                crate::vault::read_names(&doc, &pp)?,
            )
        }
    };
    Ok(EnvironmentInfo {
        name: name.to_string(),
        store,
        var_names: vars.into_iter().map(|v| v.name).collect(),
        secret_names,
        suggest_confirm: read_suggest_confirm(&doc),
    })
}

/// Load an environment: vars from `<name>.toml`, secrets from `<name>.secrets.toml`.
pub fn load_environment(root: &Path, name: &str) -> Result<Environment, StorageError> {
    check_name(root, name)?;
    let pp = plain_path(root, name);
    let doc = codec::parse(&pp, &read_plain_text(root, &pp)?)?;
    let vars = codec::read_vars(doc.as_table(), "vars", &pp)?;
    // Only file mode reads `<name>.secrets.toml`; store, unknown and
    // unreadable modes yield no secrets (use `vault::load_environment_with`).
    let is_file = matches!(
        crate::vault::read_mode(&doc, &pp),
        Ok(crate::vault::Mode::File)
    );
    let sp = secrets_path(root, name);
    let secrets = if is_file {
        load_secrets_file(root, &sp)?
    } else {
        Vec::new()
    };
    tracing::debug!(
        environment = name,
        vars = vars.len(),
        secrets = secrets.len(),
        "loaded environment"
    );
    Ok(Environment {
        name: name.to_string(),
        vars,
        secrets,
    })
}

/// Edit (or create) a file's `[vars]` table in place and return the new text.
pub(crate) fn render(
    path: &Path,
    vars: &[wisp_core::request::Var],
) -> Result<String, StorageError> {
    let doc = if path.exists() {
        codec::parse(path, &fs::read_to_string(path)?)?
    } else {
        toml_edit::DocumentMut::new()
    };
    render_doc(doc, vars)
}

/// [`render`] on an already-parsed document.
fn render_doc(
    mut doc: toml_edit::DocumentMut,
    vars: &[wisp_core::request::Var],
) -> Result<String, StorageError> {
    let table = doc.as_table_mut();
    if table.get("vars").is_none() {
        // Always emit `[vars]` for a new file, even when empty.
        table.insert("vars", toml_edit::Item::Table(toml_edit::Table::new()));
    }
    codec::write_vars(table, "vars", vars);
    Ok(doc.to_string())
}

/// Make sure `dir/.gitignore` ignores the secrets files.
pub(crate) fn ensure_gitignore(dir: &Path) -> Result<(), StorageError> {
    ensure_ignore_line(dir, IGNORE_LINE)
}

/// Make sure `dir/.gitignore` ignores the binding marker.
pub(crate) fn ensure_marker_ignored(dir: &Path) -> Result<(), StorageError> {
    ensure_ignore_line(dir, MARKER_FILE)
}

fn ensure_ignore_line(dir: &Path, line: &str) -> Result<(), StorageError> {
    let path = dir.join(".gitignore");
    fs::confined_regular_file(dir, &path, ".gitignore")?;
    if !path.exists() {
        return fs::atomic_write(&path, format!("{line}\n").as_bytes());
    }
    let mut text = fs::read_to_string(&path)?;
    if text.lines().any(|l| l.trim() == line) {
        return Ok(());
    }
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(line);
    text.push('\n');
    fs::atomic_write(&path, text.as_bytes())
}

/// True when `vars` holds a name that the file at `other` currently holds,
/// that is, a var moving from `other` into the file being written.
fn gains_moved_name(other: &Path, vars: &[wisp_core::request::Var]) -> bool {
    let current = load_vars_nofollow(other).unwrap_or_default();
    vars.iter()
        .any(|v| current.iter().any(|c| c.name == v.name))
}

#[cfg(test)]
thread_local! {
    static FAIL_SECOND_WRITE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Test hook: fails between the first and second file write.
#[cfg(test)]
fn fail_point() -> Result<(), StorageError> {
    if FAIL_SECOND_WRITE.with(|f| f.get()) {
        return Err(StorageError::Io {
            path: PathBuf::from("injected"),
            source: std::io::Error::other("injected fault"),
        });
    }
    Ok(())
}

#[cfg(not(test))]
fn fail_point() -> Result<(), StorageError> {
    Ok(())
}

/// Save an environment, editing both files in place. Takes no lock: it can
/// race the vault writers, so callers that have a [`crate::vault::VaultCtx`]
/// use [`save_environment_locked`].
pub fn save_environment(root: &Path, env: &Environment) -> Result<(), StorageError> {
    check_name(root, &env.name)?;
    let dir = root.join(DIR);
    std::fs::create_dir_all(&dir).map_err(|e| io(&dir, e))?;
    save_unlocked(root, env, &dir)
}

/// [`save_environment`] under the per-environment lock that the vault writers
/// hold, so it cannot drop `secret_names` or recreate a plaintext secrets
/// file concurrently with `set_secret` or a migration. `<env>.toml` is parsed once.
pub fn save_environment_locked(
    root: &Path,
    env: &Environment,
    ctx: &crate::vault::VaultCtx,
) -> Result<(), StorageError> {
    check_name(root, &env.name)?;
    let dir = root.join(DIR);
    std::fs::create_dir_all(&dir).map_err(|e| io(&dir, e))?;
    let _l = crate::vault_binding::env_lock(&ctx.data, &plain_path(root, &env.name))?;
    save_unlocked(root, env, &dir)
}

/// Save only the plain `[vars]` of an environment, under the per-environment
/// lock, and only while `<env>.toml` is in store mode. Refuses a file-mode (or
/// unreadable-mode) environment with an error, because there a vars-only save
/// would be read as the full set. Never reads or writes the secrets file;
/// `secrets` and `secret_names` are kept verbatim.
pub fn save_plain_vars_locked(
    root: &Path,
    name: &str,
    vars: &[wisp_core::request::Var],
    ctx: &crate::vault::VaultCtx,
) -> Result<(), StorageError> {
    check_name(root, name)?;
    let pp = plain_path(root, name);
    let _l = crate::vault_binding::env_lock(&ctx.data, &pp)?;
    if !check_plain_file(&pp)? {
        return Err(StorageError::Invalid {
            path: pp,
            key: "secrets".into(),
            message: "environment is not in store mode".into(),
        });
    }
    let doc = codec::parse(&pp, &fs::read_to_string(&pp)?)?;
    if !matches!(
        crate::vault::read_mode(&doc, &pp),
        Ok(crate::vault::Mode::Store(_))
    ) {
        return Err(StorageError::Invalid {
            path: pp,
            key: "secrets".into(),
            message: "environment is not in store mode".into(),
        });
    }
    fs::atomic_write(&pp, render_doc(doc, vars)?.as_bytes())?;
    tracing::debug!(environment = %name, "saved environment (plain vars only)");
    Ok(())
}

fn save_unlocked(root: &Path, env: &Environment, dir: &Path) -> Result<(), StorageError> {
    let pp = plain_path(root, &env.name);
    let mut plain_doc = None;
    if check_plain_file(&pp)? {
        let doc = codec::parse(&pp, &fs::read_to_string(&pp)?)?;
        // An unreadable mode (e.g. a non-string `secrets`) is not file mode:
        // fail closed, never write a secrets file.
        let is_file = matches!(
            crate::vault::read_mode(&doc, &pp),
            Ok(crate::vault::Mode::File)
        );
        if !is_file {
            if !env.secrets.is_empty() {
                return Err(StorageError::SecretsNeedStore { path: pp });
            }
            // A store-mode (or unknown-kind) environment never gets a secrets
            // file; `secrets` and `secret_names` are kept verbatim by `render`.
            fs::atomic_write(&pp, render_doc(doc, &env.vars)?.as_bytes())?;
            tracing::debug!(environment = %env.name, "saved environment (store mode, plain vars only)");
            return Ok(());
        }
        plain_doc = Some(doc);
    }
    let sp = secrets_path(root, &env.name);
    if std::fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(StorageError::Invalid {
            path: dir.to_path_buf(),
            key: "path".into(),
            message: "the environments directory must not be a symbolic link".into(),
        });
    }
    // Evaluated once and used for both decisions below.
    let sp_present = sp.exists();
    test_point("save:after-secrets-exists");
    let touches_secrets = !env.secrets.is_empty() || sp_present;
    if touches_secrets {
        fs::confined_regular_file(root, &sp, "secrets file")?;
    }
    let plain_text = match plain_doc {
        Some(doc) => render_doc(doc, &env.vars)?,
        None => render(&pp, &env.vars)?,
    };
    let secrets_text = if touches_secrets {
        Some(render(&sp, &env.secrets)?)
    } else {
        None
    };

    let plain_gains = gains_moved_name(&sp, &env.vars);
    let secrets_gains = secrets_text.is_some() && gains_moved_name(&pp, &env.secrets);
    let write_plain = || fs::atomic_write(&pp, plain_text.as_bytes());
    let write_secrets = || -> Result<(), StorageError> {
        if let Some(text) = &secrets_text {
            ensure_gitignore(dir)?;
            write_secret_nofollow(&sp, text.as_bytes())?;
        }
        Ok(())
    };
    // Write the file that gains a moved name first, so a half-failed save
    // leaves the var in both files rather than neither. A true swap (both
    // files gain a moved name) has no safe order; plain then secrets is kept.
    if secrets_gains && !plain_gains {
        write_secrets()?;
        fail_point()?;
        write_plain()?;
    } else {
        write_plain()?;
        fail_point()?;
        write_secrets()?;
    }
    let names: Vec<&str> = env
        .vars
        .iter()
        .chain(&env.secrets)
        .map(|v| v.name.as_str())
        .collect();
    tracing::debug!(environment = %env.name, ?names, "saved environment");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn h3_nofollow_read_refuses_a_link_swapped_in_after_the_check() {
        let d = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let p = d.path().join("m");
        std::fs::write(&p, "real").unwrap();
        // The check passes on a regular file...
        assert_eq!(read_nofollow(&p).unwrap(), "real");
        // ...then the name is swapped for a link to a file outside.
        let target = out.path().join("t");
        std::fs::write(&target, "outside").unwrap();
        std::fs::remove_file(&p).unwrap();
        std::os::unix::fs::symlink(&target, &p).unwrap();
        assert!(matches!(
            read_nofollow(&p),
            Err(StorageError::Invalid { .. })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn h3_nofollow_write_refuses_a_link_and_leaves_its_target() {
        let d = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let p = d.path().join("m");
        write_nofollow(&p, b"one").unwrap();
        let target = out.path().join("t");
        std::fs::write(&target, "outside").unwrap();
        std::fs::remove_file(&p).unwrap();
        std::os::unix::fs::symlink(&target, &p).unwrap();
        assert!(matches!(
            write_nofollow(&p, b"two"),
            Err(StorageError::Invalid { .. })
        ));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "outside");
    }

    /// Clears the thread's test hook when dropped, so a failed assert cannot
    /// leak it into the next test on this thread.
    #[cfg(unix)]
    struct HookGuard;
    #[cfg(unix)]
    impl Drop for HookGuard {
        fn drop(&mut self) {
            set_test_hook(None);
        }
    }
    #[cfg(unix)]
    fn hook_at(stage: &'static str, f: impl Fn() + 'static) -> HookGuard {
        set_test_hook(Some(Box::new(move |s| {
            if s == stage {
                f();
            }
        })));
        HookGuard
    }

    #[cfg(unix)]
    #[test]
    fn h3_nofollow_read_refuses_a_link_swapped_in_between_lstat_and_open() {
        let d = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let p = d.path().join("m");
        std::fs::write(&p, "real").unwrap();
        let target = out.path().join("t");
        std::fs::write(&target, "outside").unwrap();
        let (pp, tt) = (p.clone(), target.clone());
        let _g = hook_at("open:after-lstat", move || {
            std::fs::remove_file(&pp).unwrap();
            std::os::unix::fs::symlink(&tt, &pp).unwrap();
        });
        assert!(matches!(
            read_nofollow(&p),
            Err(StorageError::Invalid { .. })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn sfs_open_nonblock_fifo_swapped_in_after_lstat() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("m");
        std::fs::write(&p, "real").unwrap();
        let pp = p.clone();
        let _g = hook_at("open:after-lstat", move || {
            std::fs::remove_file(&pp).unwrap();
            let st = std::process::Command::new("mkfifo")
                .arg(&pp)
                .status()
                .unwrap();
            assert!(st.success());
        });
        static HUNG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let (tx, rx) = std::sync::mpsc::channel();
        let q = p.clone();
        // The hook is per thread, so run the open on this thread and watch
        // from another: a blocking open would never send.
        let dog = std::thread::spawn(move || {
            if rx.recv_timeout(std::time::Duration::from_secs(10)).is_err() {
                HUNG.store(true, std::sync::atomic::Ordering::SeqCst);
                // Unblock a stuck open by opening the write end.
                let _ = std::fs::OpenOptions::new().write(true).open(&q);
            }
        });
        let r = open_nofollow(&p);
        let _ = tx.send(());
        dog.join().unwrap();
        assert!(
            !HUNG.load(std::sync::atomic::Ordering::SeqCst),
            "open blocked"
        );
        assert!(matches!(r, Err(StorageError::Invalid { .. })), "{r:?}");
    }

    #[test]
    fn sfs_gains_moved_name_ignores_a_symlink() {
        let d = tempfile::tempdir().unwrap();
        let real = d.path().join("real.toml");
        std::fs::write(&real, "[vars]\nhost = \"x\"\n").unwrap();
        let link = d.path().join("link.toml");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, &link).unwrap();
        #[cfg(windows)]
        if std::os::windows::fs::symlink_file(&real, &link).is_err() {
            return;
        }
        let v = wisp_core::request::Var {
            name: "host".into(),
            value: "x".into(),
        };
        assert!(!gains_moved_name(&link, &[v]));
    }

    #[cfg(unix)]
    #[test]
    fn h3_nofollow_read_refuses_a_file_replaced_between_open_and_recheck() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("m");
        std::fs::write(&p, "real").unwrap();
        let (pp, other) = (p.clone(), d.path().join("other"));
        let _g = hook_at("open:after-open", move || {
            std::fs::write(&other, "swapped").unwrap();
            std::fs::rename(&other, &pp).unwrap();
        });
        // The handle is the old file; the name now is a different regular file.
        assert!(matches!(
            read_nofollow(&p),
            Err(StorageError::Invalid { .. })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn h3_nofollow_write_refuses_a_link_swapped_in_before_the_rename() {
        let d = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let p = d.path().join("m");
        std::fs::write(&p, "one").unwrap();
        let target = out.path().join("t");
        std::fs::write(&target, "outside").unwrap();
        let (pp, tt) = (p.clone(), target.clone());
        let _g = hook_at("write:before-rename", move || {
            std::fs::remove_file(&pp).unwrap();
            std::os::unix::fs::symlink(&tt, &pp).unwrap();
        });
        assert!(matches!(
            write_nofollow(&p, b"two"),
            Err(StorageError::Invalid { .. })
        ));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "outside");
        // The link is still a link (not replaced) and no temp file is left.
        assert!(
            std::fs::symlink_metadata(&p)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn h3_save_evaluates_secrets_existence_once_for_both_decisions() {
        let d = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let target = out.path().join("t");
        std::fs::write(&target, "[vars]\nk = \"v\"\n").unwrap();
        let sp = secrets_path(d.path(), "dev");
        let tt = target.clone();
        // The secrets file appears after the first look and before the second
        // would have run: the single result ("absent") must govern both.
        let _g = hook_at("save:after-secrets-exists", move || {
            std::os::unix::fs::symlink(&tt, &sp).unwrap();
        });
        let env = Environment {
            name: "dev".into(),
            vars: vec![],
            secrets: vec![],
        };
        save_environment(d.path(), &env).unwrap();
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "[vars]\nk = \"v\"\n"
        );
    }

    #[test]
    fn h3_nofollow_write_replaces_a_regular_file_privately() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("m");
        write_nofollow(&p, b"one").unwrap();
        write_nofollow(&p, b"two").unwrap();
        assert_eq!(read_nofollow(&p).unwrap(), "two");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    use wisp_core::request::Var;

    fn var(n: &str, v: &str) -> Var {
        Var {
            name: n.into(),
            value: v.into(),
        }
    }

    fn write(root: &Path, file: &str, text: &str) {
        let d = root.join(DIR);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(file), text).unwrap();
    }

    fn read(root: &Path, file: &str) -> String {
        std::fs::read_to_string(root.join(DIR).join(file)).unwrap()
    }

    #[test]
    fn a_plain_only_save_refuses_a_file_mode_environment() {
        let t = tempfile::tempdir().unwrap();
        let data = crate::data_dir::DataDir::at(tempfile::tempdir().unwrap().keep());
        let ctx = crate::vault::VaultCtx::new(data);
        write(t.path(), "dev.toml", "[vars]\nhost = \"a\"\n");
        write(
            t.path(),
            "dev.secrets.toml",
            "[vars]\nA = \"1\"\nB = \"2\"\n",
        );
        let before = read(t.path(), "dev.secrets.toml");
        let r = save_plain_vars_locked(t.path(), "dev", &[var("host", "b")], &ctx);
        assert!(r.is_err());
        assert_eq!(read(t.path(), "dev.secrets.toml"), before);
        assert!(read(t.path(), "dev.toml").contains("\"a\""));
    }

    #[test]
    fn a_plain_only_save_keeps_secret_names_in_store_mode() {
        let t = tempfile::tempdir().unwrap();
        let data = crate::data_dir::DataDir::at(tempfile::tempdir().unwrap().keep());
        let ctx = crate::vault::VaultCtx::new(data);
        write(
            t.path(),
            "dev.toml",
            "secrets = \"keychain\"\nsecret_names = [\"A\", \"B\"]\n[vars]\nhost = \"a\"\n",
        );
        save_plain_vars_locked(t.path(), "dev", &[var("host", "b")], &ctx).unwrap();
        let text = read(t.path(), "dev.toml");
        assert!(text.contains("keychain"));
        assert!(text.contains("\"A\"") && text.contains("\"B\""));
        assert!(text.contains("\"b\""));
        assert!(!t.path().join(DIR).join("dev.secrets.toml").exists());
    }

    #[test]
    fn loads_vars_and_secrets() {
        let t = tempfile::tempdir().unwrap();
        write(t.path(), "dev.toml", "[vars]\nhost = \"a\"\n");
        write(t.path(), "dev.secrets.toml", "[vars]\ntoken = \"s\"\n");
        let env = load_environment(t.path(), "dev").unwrap();
        assert_eq!(env.vars, vec![var("host", "a")]);
        assert_eq!(env.secrets, vec![var("token", "s")]);
    }

    #[test]
    fn lists_sorted_without_secrets() {
        let t = tempfile::tempdir().unwrap();
        assert!(list_environments(t.path()).unwrap().is_empty());
        write(t.path(), "prod.toml", "");
        write(t.path(), "dev.secrets.toml", "");
        write(t.path(), "dev.toml", "");
        assert_eq!(list_environments(t.path()).unwrap(), ["dev", "prod"]);
    }

    #[test]
    fn gitignore_created_and_appended_once() {
        let t = tempfile::tempdir().unwrap();
        write(t.path(), ".gitignore", "foo\n");
        let env = Environment {
            name: "dev".into(),
            vars: vec![],
            secrets: vec![var("token", "s")],
        };
        save_environment(t.path(), &env).unwrap();
        save_environment(t.path(), &env).unwrap();
        assert_eq!(read(t.path(), ".gitignore"), "foo\n*.secrets.toml\n");

        let t2 = tempfile::tempdir().unwrap();
        save_environment(t2.path(), &env).unwrap();
        assert_eq!(read(t2.path(), ".gitignore"), "*.secrets.toml\n");
    }

    #[test]
    fn moving_var_to_secret_removes_from_plain() {
        let t = tempfile::tempdir().unwrap();
        write(
            t.path(),
            "dev.toml",
            "[vars]\nhost = \"a\"\ntoken = \"s\"\n",
        );
        let env = Environment {
            name: "dev".into(),
            vars: vec![var("host", "a")],
            secrets: vec![var("token", "s")],
        };
        save_environment(t.path(), &env).unwrap();
        assert!(!read(t.path(), "dev.toml").contains("token"));
        assert!(read(t.path(), "dev.secrets.toml").contains("token = \"s\""));
        let back = load_environment(t.path(), "dev").unwrap();
        assert_eq!(back, env);
    }

    #[test]
    fn edit_preserves_comments() {
        let t = tempfile::tempdir().unwrap();
        let src = "# top\n[vars]\n# the host\nhost = \"a\"\nport = \"1\" # port\n";
        write(t.path(), "dev.toml", src);
        let env = Environment {
            name: "dev".into(),
            vars: vec![var("host", "b"), var("port", "1")],
            secrets: vec![],
        };
        save_environment(t.path(), &env).unwrap();
        let out = read(t.path(), "dev.toml");
        let diff = src.lines().zip(out.lines()).filter(|(a, b)| a != b).count();
        assert_eq!(src.lines().count(), out.lines().count());
        assert_eq!(diff, 1);
    }

    #[test]
    fn no_secrets_file_when_unneeded() {
        let t = tempfile::tempdir().unwrap();
        let env = Environment {
            name: "dev".into(),
            vars: vec![var("a", "b")],
            secrets: vec![],
        };
        save_environment(t.path(), &env).unwrap();
        assert!(!t.path().join(DIR).join("dev.secrets.toml").exists());
        assert!(!t.path().join(DIR).join(".gitignore").exists());
    }

    #[cfg(unix)]
    #[test]
    fn secrets_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let env = Environment {
            name: "dev".into(),
            vars: vec![],
            secrets: vec![var("k", "v")],
        };
        save_environment(t.path(), &env).unwrap();
        let mode = std::fs::metadata(t.path().join(DIR).join("dev.secrets.toml"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn rejects_secrets_suffix_name_without_clobbering() {
        let t = tempfile::tempdir().unwrap();
        let dev = Environment {
            name: "dev".into(),
            vars: vec![var("host", "a")],
            secrets: vec![var("token", "s3cret")],
        };
        save_environment(t.path(), &dev).unwrap();
        for name in ["dev.secrets", "dev.SECRETS"] {
            let evil = Environment {
                name: name.into(),
                vars: vec![var("x", "y")],
                secrets: vec![],
            };
            assert!(save_environment(t.path(), &evil).is_err());
            assert!(load_environment(t.path(), name).is_err());
        }
        let back = load_environment(t.path(), "dev").unwrap();
        assert_eq!(back.secrets, vec![var("token", "s3cret")]);
    }

    #[test]
    fn rejects_unsafe_names() {
        let t = tempfile::tempdir().unwrap();
        for name in [
            "C:evil", "dev:x", "a\\b", "a/b", "a..b", ".x", "x.", "", "con", "NUL.txt", "com1",
            "a\u{1}b", "a b",
        ] {
            assert!(load_environment(t.path(), name).is_err(), "{name:?}");
        }
        assert!(check_name(t.path(), "dev-1_a.b").is_ok());
    }

    #[test]
    fn list_skips_dirs_and_invalid_names() {
        let t = tempfile::tempdir().unwrap();
        write(t.path(), "ok.toml", "");
        write(t.path(), "a..b.toml", "");
        std::fs::create_dir_all(t.path().join(DIR).join("x.toml")).unwrap();
        assert_eq!(list_environments(t.path()).unwrap(), ["ok"]);
    }

    #[cfg(unix)]
    #[test]
    fn lists_symlinked_env_and_skips_dangling() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "real.toml.src", "[vars]\n");
        let dir = d.path().join(DIR);
        std::os::unix::fs::symlink(dir.join("real.toml.src"), dir.join("dev.toml")).unwrap();
        std::os::unix::fs::symlink(dir.join("missing"), dir.join("gone.toml")).unwrap();
        write(d.path(), "prod.toml", "[vars]\n");
        assert_eq!(list_environments(d.path()).unwrap(), vec!["dev", "prod"]);
    }

    fn save_with_fault(root: &Path, env: &Environment) {
        FAIL_SECOND_WRITE.with(|f| f.set(true));
        let r = save_environment(root, env);
        FAIL_SECOND_WRITE.with(|f| f.set(false));
        assert!(r.is_err());
    }

    #[test]
    fn var_moving_plain_to_secrets_survives_a_failed_second_write() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "dev.toml", "[vars]\ntoken = \"x\"\n");
        let env = Environment {
            name: "dev".into(),
            vars: vec![],
            secrets: vec![var("token", "x")],
        };
        save_with_fault(d.path(), &env);
        let loaded = load_environment(d.path(), "dev").unwrap();
        assert!(
            loaded
                .vars
                .iter()
                .chain(&loaded.secrets)
                .any(|v| v.name == "token")
        );
    }

    #[test]
    fn var_moving_secrets_to_plain_survives_a_failed_second_write() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "dev.toml", "[vars]\n");
        write(d.path(), "dev.secrets.toml", "[vars]\ntoken = \"x\"\n");
        let env = Environment {
            name: "dev".into(),
            vars: vec![var("token", "x")],
            secrets: vec![],
        };
        save_with_fault(d.path(), &env);
        let loaded = load_environment(d.path(), "dev").unwrap();
        assert!(
            loaded
                .vars
                .iter()
                .chain(&loaded.secrets)
                .any(|v| v.name == "token")
        );
    }

    #[test]
    fn var_moving_to_secrets_survives_when_plain_also_gains_a_name() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "dev.toml", "[vars]\na = \"1\"\ntoken = \"x\"\n");
        let env = Environment {
            name: "dev".into(),
            vars: vec![var("a", "1"), var("b", "2")],
            secrets: vec![var("token", "x")],
        };
        save_with_fault(d.path(), &env);
        let loaded = load_environment(d.path(), "dev").unwrap();
        assert!(
            loaded
                .vars
                .iter()
                .chain(&loaded.secrets)
                .any(|v| v.name == "token")
        );
    }

    #[test]
    fn reserved_device_names_cover_the_full_set() {
        use crate::fs::is_reserved_device_name as r;
        let mut names = vec!["CON", "PRN", "AUX", "NUL"];
        let nums: Vec<String> = (0..=9)
            .flat_map(|n| [format!("COM{n}"), format!("LPT{n}")])
            .chain(
                [
                    "COM\u{b9}",
                    "COM\u{b2}",
                    "COM\u{b3}",
                    "LPT\u{b9}",
                    "LPT\u{b2}",
                    "LPT\u{b3}",
                ]
                .map(String::from),
            )
            .collect();
        names.extend(nums.iter().map(String::as_str));
        for n in names {
            for v in [
                n.to_string(),
                n.to_lowercase(),
                format!("{n}.txt"),
                format!("{}.json", n.to_lowercase()),
                format!("{n} .x"),
                format!("{n}."),
            ] {
                assert!(r(&v), "{v} should be reserved");
            }
        }
        for n in ["COM10", "CONSOLE", "LPT", "COM", "xCON", "CON-1", "NULL"] {
            assert!(!r(n), "{n} should not be reserved");
            assert!(!r(&format!("{n}.txt")), "{n}.txt should not be reserved");
        }
    }

    #[test]
    fn environment_rejects_com0_and_lpt0() {
        for n in ["COM0", "com0", "LPT0", "lpt0.x", "COM1", "CON"] {
            assert!(!valid_name(n), "{n}");
        }
        assert!(valid_name("COM10"));
    }
}
