//! The Variables view's pure model: rows, the rule line, and the plan for an edit.
//!
//! Nothing here reads a keychain or a file. A secret's value is masked before it becomes row
//! text, and a pending secret value lives only in a [`SecretValue`], whose `Debug` is redacted.

use std::path::PathBuf;

use wisp_core::redact::is_credential_name;
use wisp_core::request::{CollectionDefaults, Environment, FolderDefaults, Request, Var};
use wisp_core::resolve::{Location, Scope, VarEntry, VarListing, VarRow, VarSource, list_vars};
use wisp_storage::vault::{FailReason, LoadStatus, SecretValue};

use crate::theme::ChipToken;
use crate::ui::url_bar::location_text;
use crate::vault::{EnvState, EnvStatus};

/// The line above the list.
pub const RULE_LINE: &str = "The closest value wins: request › folder › environment › collection";
/// What stands in for a secret's value.
pub const MASK: &str = "••••••••";
/// The Secret checkbox's label.
pub const SECRET_LABEL: &str = "Hidden on screen, never written to collection files or history";

/// One folder between the collection root and the request.
#[derive(Debug, Clone)]
pub struct FolderSlot {
    pub name: String,
    pub dir: PathBuf,
    pub defaults: FolderDefaults,
}

/// Where an environment's secrets are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Store {
    File,
    Keychain,
    /// Keychain mode with a leftover `<env>.secrets.toml`: the values are split.
    Mixed,
    /// Keychain mode that is not enabled for this collection yet: enabling it comes first.
    Unbound,
    /// Not loaded or fell back: secrets cannot be written.
    Other,
}

impl Store {
    pub fn of(status: Option<&EnvStatus>) -> Self {
        match status.map(|s| &s.state) {
            Some(EnvState::Loaded {
                status: LoadStatus::File,
                ..
            }) => Self::File,
            Some(EnvState::Loaded {
                status: LoadStatus::Store { .. },
                secrets_file: true,
                ..
            }) => Self::Mixed,
            Some(EnvState::Loaded {
                status: LoadStatus::Store { .. },
                ..
            }) => Self::Keychain,
            Some(EnvState::Loaded {
                status:
                    LoadStatus::Failed {
                        reason: FailReason::Unbound | FailReason::NoCollectionId,
                    },
                ..
            }) => Self::Unbound,
            _ => Self::Other,
        }
    }

    /// The word shown after "kept in:".
    pub fn text(self, status: Option<&EnvStatus>) -> String {
        match self {
            Self::File => "file".into(),
            Self::Keychain => "Keychain".into(),
            Self::Mixed => "mixed".into(),
            Self::Unbound | Self::Other => {
                status.map_or("not loaded", EnvStatus::mode_label).into()
            }
        }
    }
}

/// "Secrets in <env> are kept in: <store>".
pub fn store_line(env: &str, store_text: &str) -> String {
    format!("Secrets in {env} are kept in: {store_text}")
}

/// Everything the view needs, owned, so a row never borrows the workspace. Holds the loaded
/// environment, so it has no `Debug`: nothing may print it.
#[derive(Clone)]
pub struct Snapshot {
    /// Empty for a scratch tab outside any collection.
    pub root: PathBuf,
    /// The request's tab title.
    pub title: String,
    pub request: Request,
    /// Outermost first, as `Scope::folders`.
    pub folders: Vec<FolderSlot>,
    pub collection: CollectionDefaults,
    pub env: Option<Environment>,
    pub store: Store,
    /// Secret names the environment lists but whose values did not load (a fresh clone).
    pub unresolved: Vec<String>,
}

impl Snapshot {
    pub fn scope(&self) -> Scope<'_> {
        Scope {
            collection: &self.collection,
            folders: self.folders.iter().map(|f| &f.defaults).collect(),
            environment: self.env.as_ref(),
        }
    }

    pub fn listing(&self) -> VarListing {
        list_vars(&self.request, &self.scope())
    }

    pub fn labels(&self) -> Labels {
        Labels {
            folders: self.folders.iter().map(|f| f.name.clone()).collect(),
            env: self.env.as_ref().map(|e| e.name.clone()),
            store: self.store,
            unresolved: self.unresolved.clone(),
        }
    }

    /// Which layers already hold `name`.
    pub fn existing(&self, name: &str) -> Existing {
        let mut ex = existing(self.env.as_ref(), name);
        ex.env_secret |= self.unresolved.iter().any(|n| n == name);
        ex.request_var = self.request.vars.iter().any(|v| v.name == name);
        ex.shadowed = self
            .folders
            .iter()
            .any(|f| f.defaults.vars.iter().any(|v| v.name == name))
            || self.collection.vars.iter().any(|v| v.name == name);
        ex
    }
}

/// The names a source chip can show.
#[derive(Debug, Clone)]
pub struct Labels {
    pub folders: Vec<String>,
    pub env: Option<String>,
    pub store: Store,
    pub unresolved: Vec<String>,
}

impl Labels {
    /// The chip text and token colour of `source`.
    pub fn chip(&self, source: &VarSource) -> (String, ChipToken) {
        let env = || self.env.clone().unwrap_or_else(|| "environment".into());
        match source {
            VarSource::Request => ("request".into(), ChipToken::Request),
            VarSource::Folder(i) => (
                self.folders
                    .get(*i)
                    .cloned()
                    .unwrap_or_else(|| "folder".into()),
                ChipToken::Folder,
            ),
            VarSource::Environment => (env(), ChipToken::Environment),
            VarSource::Secret => (env(), ChipToken::Secret),
            VarSource::Collection => ("collection".into(), ChipToken::Collection),
        }
    }

    fn store_name(&self) -> &'static str {
        match self.store {
            Store::File => "file",
            Store::Keychain | Store::Mixed => "Keychain",
            Store::Unbound | Store::Other => "secret store",
        }
    }
}

/// One other layer that sets the name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerView {
    pub chip: String,
    pub token: ChipToken,
    /// Masked when the layer is a secret. Shown struck through.
    pub text: String,
}

/// One row of the list. Holds no secret value: only the mask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowView {
    pub name: String,
    /// The value that will be sent (the mask for a secret); empty when missing.
    pub value: String,
    pub chip: String,
    pub token: ChipToken,
    pub secret: bool,
    /// "Keychain" or "file" for a secret.
    pub store: Option<&'static str>,
    pub missing: bool,
    pub layers: Vec<LayerView>,
    pub used_at: Vec<String>,
    /// Set by the view when an edit is pending.
    pub unsaved: bool,
}

/// True when `name`'s value is masked on screen even when plain: a credential name
/// (`api_token`, `password`), as the old Vars tab did.
pub fn masked_name(name: &str) -> bool {
    is_credential_name(name)
}

fn shown(name: &str, e: &VarEntry) -> String {
    if e.secret || masked_name(name) {
        MASK.into()
    } else {
        e.sent.clone().unwrap_or_else(|| e.raw.clone())
    }
}

fn layer(labels: &Labels, name: &str, e: &VarEntry) -> LayerView {
    let (chip, token) = labels.chip(&e.source);
    LayerView {
        chip,
        token,
        text: if e.secret || masked_name(name) {
            MASK.into()
        } else {
            e.raw.clone()
        },
    }
}

pub fn row_view(row: &VarRow, labels: &Labels) -> RowView {
    let (value, chip, token, secret) = match &row.winner {
        Some(w) => {
            let (chip, token) = labels.chip(&w.source);
            (shown(&row.name, w), chip, token, w.secret)
        }
        None => (String::new(), "missing".into(), ChipToken::Request, false),
    };
    // A listed secret whose value did not load: missing, but a secret all the same.
    let unresolved = row.winner.is_none() && labels.unresolved.contains(&row.name);
    RowView {
        name: row.name.clone(),
        value,
        chip,
        token,
        secret: secret || unresolved,
        store: if unresolved
            || row
                .winner
                .as_ref()
                .is_some_and(|w| w.source == VarSource::Secret)
        {
            Some(labels.store_name())
        } else {
            None
        },
        missing: row.winner.is_none(),
        layers: row
            .shadowed
            .iter()
            .map(|s| layer(labels, &row.name, s))
            .collect(),
        used_at: row.used_at.iter().map(used_text).collect(),
        unsaved: false,
    }
}

fn used_text(l: &Location) -> String {
    location_text(l)
}

/// The rows split for the view: used (including missing) first, then set-but-unused.
pub fn split_rows(listing: &VarListing, labels: &Labels) -> (Vec<RowView>, Vec<RowView>) {
    let (used, unused): (Vec<&VarRow>, Vec<&VarRow>) =
        listing.rows.iter().partition(|r| !r.used_at.is_empty());
    (
        used.into_iter().map(|r| row_view(r, labels)).collect(),
        unused.into_iter().map(|r| row_view(r, labels)).collect(),
    )
}

/// "Show everything in <env>": every variable and secret of the environment.
pub fn everything(env: &Environment, labels: &Labels) -> Vec<RowView> {
    let mk = |v: &Var, secret: bool| RowView {
        name: v.name.clone(),
        value: if secret || masked_name(&v.name) {
            MASK.into()
        } else {
            v.value.clone()
        },
        chip: env.name.clone(),
        token: if secret {
            ChipToken::Secret
        } else {
            ChipToken::Environment
        },
        secret,
        store: secret.then(|| labels.store_name()),
        missing: false,
        layers: Vec::new(),
        used_at: Vec::new(),
        unsaved: false,
    };
    let unresolved = labels
        .unresolved
        .iter()
        .filter(|n| !env.secrets.iter().any(|v| &v.name == *n))
        .map(|n| RowView {
            value: String::new(),
            missing: true,
            ..mk(
                &Var {
                    name: n.clone(),
                    value: String::new(),
                },
                true,
            )
        });
    env.vars
        .iter()
        .map(|v| mk(v, false))
        .chain(env.secrets.iter().map(|v| mk(v, true)))
        .chain(unresolved)
        .collect()
}

// ---- editing ----

/// Where a changed value is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Environment,
    Request,
    /// Index into `Snapshot::folders`.
    Folder(usize),
    Collection,
}

/// The places to offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceChoices {
    pub primary: Vec<Place>,
    /// "More places: folder, collection".
    pub more: Vec<Place>,
    /// Said beside the choice when it is limited.
    pub note: Option<&'static str>,
}

pub const SECRET_PLACE_NOTE: &str = "Secrets are kept per environment, so this is the only place.";

pub fn place_choices(secret: bool, folders: usize) -> PlaceChoices {
    if secret {
        return PlaceChoices {
            primary: vec![Place::Environment],
            more: Vec::new(),
            note: Some(SECRET_PLACE_NOTE),
        };
    }
    PlaceChoices {
        primary: vec![Place::Environment, Place::Request],
        more: (0..folders)
            .map(Place::Folder)
            .chain(std::iter::once(Place::Collection))
            .collect(),
        note: None,
    }
}

pub fn place_label(place: Place, env: &str, folders: &[String]) -> String {
    match place {
        Place::Environment => format!("every request in {env}"),
        Place::Request => "only this request".into(),
        Place::Folder(i) => format!("folder {}", folders.get(i).map_or("?", String::as_str)),
        Place::Collection => "the whole collection".into(),
    }
}

/// The file a plain value lands in, for the "written in plain text" confirmation.
pub fn place_file(place: Place, env: &str, folders: &[String]) -> String {
    match place {
        Place::Environment => format!("environments/{env}.toml"),
        Place::Request => "the request file".into(),
        Place::Folder(i) => format!("{}/folder.toml", folders.get(i).map_or("?", String::as_str)),
        Place::Collection => "collection.toml".into(),
    }
}

/// The confirmation shown in place when Secret is unchecked.
pub fn plain_confirm(file: &str) -> String {
    format!("This value will be written to {file} in plain text")
}

/// True while unchecking Secret still waits for the user's confirmation.
pub fn needs_plain_confirm(was_secret: bool, now_secret: bool, confirmed: bool) -> bool {
    was_secret && !now_secret && !confirmed
}

/// One pending edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub name: String,
    pub value: SecretValue,
    pub secret: bool,
    pub place: Place,
    /// Remove the name from `place` instead of setting it: the environment variable or secret,
    /// or the request variable.
    pub delete: bool,
    /// A request variable renamed from this name (its first occurrence keeps its position).
    pub rename_from: Option<String>,
}

impl Edit {
    /// A secret always lands in the environment.
    pub fn normalised(mut self) -> Self {
        self.name = self.name.trim().to_string();
        if self.secret {
            self.place = Place::Environment;
        }
        if self.rename_from.as_deref() == Some(self.name.as_str()) {
            self.rename_from = None;
        }
        self
    }

    /// The name this edit is pending under: the original name of a renamed variable.
    pub fn key(&self) -> &str {
        self.rename_from.as_deref().unwrap_or(&self.name)
    }

    /// Refuse an edit Save would misplace. `request` holds the request's variable names now.
    pub fn validate(&self, has_env: bool, request: &[String]) -> Result<(), &'static str> {
        if self.name.is_empty() {
            return Err("Enter a variable name");
        }
        if self.name.starts_with('$') || self.name.contains(['{', '}']) {
            return Err("A variable name cannot start with $ or contain braces");
        }
        if !has_env && (self.secret || self.place == Place::Environment) {
            return Err("Select an environment first");
        }
        if self.rename_from.is_some()
            && (self.secret || self.delete || self.place != Place::Request)
        {
            return Err(RENAME_NOTE);
        }
        // Renaming onto a name the request already uses would leave two of it, and the
        // first, the one that wins, would be overwritten.
        if self.rename_clash(request) {
            return Err(RENAME_TAKEN);
        }
        Ok(())
    }

    /// True when this renames onto a name `request` already uses.
    pub fn rename_clash(&self, request: &[String]) -> bool {
        self.rename_from.is_some() && request.contains(&self.name)
    }
}

/// Which environment layers already hold the name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Existing {
    pub env_var: bool,
    pub env_secret: bool,
    /// The request itself sets the name.
    pub request_var: bool,
    /// A folder in the chain or the collection also sets the name.
    pub shadowed: bool,
}

pub fn existing(env: Option<&Environment>, name: &str) -> Existing {
    env.map_or_else(Existing::default, |e| Existing {
        env_var: e.vars.iter().any(|v| v.name == name),
        env_secret: e.secrets.iter().any(|v| v.name == name),
        request_var: false,
        shadowed: false,
    })
}

/// One write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    SetSecret {
        name: String,
        value: SecretValue,
    },
    DeleteSecret {
        name: String,
    },
    SetEnvVar {
        name: String,
        value: String,
    },
    RemoveEnvVar {
        name: String,
    },
    SetFolderVar {
        folder: usize,
        name: String,
        value: String,
    },
    SetCollectionVar {
        name: String,
        value: String,
    },
    SetRequestVar {
        name: String,
        value: String,
    },
    RemoveRequestVar {
        name: String,
    },
    RenameRequestVar {
        from: String,
        to: String,
    },
}

/// The writes for `edit`, in the order that never loses a value: the layer that gains the value
/// is written before the layer that loses it.
pub fn plan(edit: &Edit, ex: &Existing) -> Vec<Op> {
    let edit = edit.clone().normalised();
    let name = edit.name.clone();
    let text = edit.value.expose().to_string();
    if edit.delete && edit.place == Place::Request && !edit.secret {
        return vec![Op::RemoveRequestVar { name }];
    }
    if let Some(from) = edit
        .rename_from
        .clone()
        .filter(|_| edit.place == Place::Request && !edit.secret && !edit.delete)
    {
        return vec![
            Op::RenameRequestVar {
                from,
                to: name.clone(),
            },
            Op::SetRequestVar { name, value: text },
        ];
    }
    if edit.delete {
        return if edit.secret {
            vec![Op::DeleteSecret { name }]
        } else {
            vec![Op::RemoveEnvVar { name }]
        };
    }
    if edit.secret {
        let mut ops = vec![Op::SetSecret {
            name: name.clone(),
            value: edit.value,
        }];
        if ex.env_var {
            ops.push(Op::RemoveEnvVar { name: name.clone() });
        }
        // A request variable made secret leaves the request (saved with the request).
        if ex.request_var {
            ops.push(Op::RemoveRequestVar { name });
        }
        return ops;
    }
    match edit.place {
        Place::Environment => {
            let mut ops = vec![Op::SetEnvVar {
                name: name.clone(),
                value: text,
            }];
            if ex.env_secret {
                ops.push(Op::DeleteSecret { name });
            }
            ops
        }
        Place::Request => vec![Op::SetRequestVar { name, value: text }],
        Place::Folder(folder) => vec![Op::SetFolderVar {
            folder,
            name,
            value: text,
        }],
        Place::Collection => vec![Op::SetCollectionVar { name, value: text }],
    }
}

/// Where writes go. Each method is one existing storage or vault call.
pub trait Backend {
    fn set_secret(&mut self, name: &str, value: &SecretValue) -> Result<(), String>;
    fn delete_secret(&mut self, name: &str) -> Result<(), String>;
    fn set_env_var(&mut self, name: &str, value: &str) -> Result<(), String>;
    fn remove_env_var(&mut self, name: &str) -> Result<(), String>;
    fn set_folder_var(&mut self, folder: usize, name: &str, value: &str) -> Result<(), String>;
    fn set_collection_var(&mut self, name: &str, value: &str) -> Result<(), String>;
    fn set_request_var(&mut self, name: &str, value: &str) -> Result<(), String>;
    fn remove_request_var(&mut self, name: &str) -> Result<(), String>;
    fn rename_request_var(&mut self, from: &str, to: &str) -> Result<(), String>;
}

/// How far a run got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub done: usize,
    pub error: Option<String>,
}

/// Run `ops` in order and stop at the first failure.
pub fn apply(ops: &[Op], b: &mut dyn Backend) -> Applied {
    for (i, op) in ops.iter().enumerate() {
        let r = match op {
            Op::SetSecret { name, value } => b.set_secret(name, value),
            Op::DeleteSecret { name } => b.delete_secret(name),
            Op::SetEnvVar { name, value } => b.set_env_var(name, value),
            Op::RemoveEnvVar { name } => b.remove_env_var(name),
            Op::SetFolderVar {
                folder,
                name,
                value,
            } => b.set_folder_var(*folder, name, value),
            Op::SetCollectionVar { name, value } => b.set_collection_var(name, value),
            Op::SetRequestVar { name, value } => b.set_request_var(name, value),
            Op::RemoveRequestVar { name } => b.remove_request_var(name),
            Op::RenameRequestVar { from, to } => b.rename_request_var(from, to),
        };
        if let Err(e) = r {
            return Applied {
                done: i,
                error: Some(e),
            };
        }
    }
    Applied {
        done: ops.len(),
        error: None,
    }
}

/// How far a run of several edits got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunResult {
    /// Edits fully written, from the front.
    pub saved: usize,
    /// The edit that failed and why; nothing after it ran.
    pub error: Option<(String, String)>,
    /// Indices of the edits that wrote request-variable ops (to the tab draft, not to disk).
    pub request_edits: Vec<usize>,
}

/// Run every edit's plan in order and stop at the first failure. Which environment layers hold
/// a name is tracked as the writes land, so a later edit plans against the new state.
pub fn run_edits(
    edits: &[Edit],
    env: Option<&Environment>,
    request: &[Var],
    unresolved: &[String],
    b: &mut dyn Backend,
) -> RunResult {
    let mut vars: Vec<String> = env.map_or_else(Vec::new, |e| {
        e.vars.iter().map(|v| v.name.clone()).collect()
    });
    let mut secrets: Vec<String> = env.map_or_else(Vec::new, |e| {
        e.secrets.iter().map(|v| v.name.clone()).collect()
    });
    secrets.extend(unresolved.iter().cloned());
    let mut reqs: Vec<String> = request.iter().map(|v| v.name.clone()).collect();
    let mut request_edits = Vec::new();
    for (i, edit) in edits.iter().enumerate() {
        let name = edit.name.trim();
        let ex = Existing {
            env_var: vars.iter().any(|n| n == name),
            env_secret: secrets.iter().any(|n| n == name),
            request_var: reqs.iter().any(|n| n == name),
            shadowed: false,
        };
        // Checked again against the state Save sees: an earlier edit may have taken the name.
        if edit.rename_clash(&reqs) {
            return RunResult {
                saved: i,
                error: Some((name.to_string(), RENAME_TAKEN.to_string())),
                request_edits,
            };
        }
        let ops = plan(edit, &ex);
        let applied = apply(&ops, b);
        if ops[..applied.done].iter().any(|op| {
            matches!(
                op,
                Op::SetRequestVar { .. }
                    | Op::RemoveRequestVar { .. }
                    | Op::RenameRequestVar { .. }
            )
        }) {
            request_edits.push(i);
        }
        for op in &ops[..applied.done] {
            match op {
                Op::SetSecret { name, .. } => secrets.push(name.clone()),
                Op::DeleteSecret { name } => secrets.retain(|n| n != name),
                Op::SetEnvVar { name, .. } => vars.push(name.clone()),
                Op::RemoveEnvVar { name } => vars.retain(|n| n != name),
                Op::SetRequestVar { name, .. } => reqs.push(name.clone()),
                Op::RemoveRequestVar { name } => reqs.retain(|n| n != name),
                Op::RenameRequestVar { from, to } => {
                    reqs.retain(|n| n != from);
                    reqs.push(to.clone());
                }
                _ => {}
            }
        }
        if let Some(e) = applied.error {
            return RunResult {
                saved: i,
                error: Some((name.to_string(), e)),
                request_edits,
            };
        }
    }
    RunResult {
        saved: edits.len(),
        error: None,
        request_edits,
    }
}

/// Set `name` to `value` in `vars`: replace the first match, else append.
pub fn set_var(vars: &mut Vec<Var>, name: &str, value: &str) {
    match vars.iter_mut().find(|v| v.name == name) {
        Some(v) => v.value = value.to_string(),
        None => vars.push(Var {
            name: name.to_string(),
            value: value.to_string(),
        }),
    }
}

pub fn remove_var(vars: &mut Vec<Var>, name: &str) {
    vars.retain(|v| v.name != name);
}

/// Rename the first variable called `from` to `to`, keeping its value and position.
pub fn rename_var(vars: &mut [Var], from: &str, to: &str) {
    if let Some(v) = vars.iter_mut().find(|v| v.name == from) {
        v.name = to.to_string();
    }
}

/// Why the Secret checkbox is off for a variable that lives in a folder or the collection.
pub const SHARED_SECRET_NOTE: &str =
    "A folder or collection variable cannot be made secret here: it would change other requests";

/// Why Secret cannot be checked for a variable whose value comes from `source`, if it cannot.
pub fn secret_lock(source: Option<&VarSource>) -> Option<&'static str> {
    matches!(source, Some(VarSource::Folder(_) | VarSource::Collection))
        .then_some(SHARED_SECRET_NOTE)
}

/// True when `edit` writes the environment layer.
pub fn touches_env(edit: &Edit) -> bool {
    edit.secret || (edit.delete && edit.place != Place::Request) || edit.place == Place::Environment
}

/// Why Secret is off for a request variable whose name a folder or the collection also sets.
pub const SHADOWED_SECRET_NOTE: &str = "A folder or the collection also sets this name: a secret here would change what other requests use, so it stays a plain request variable";

/// Why a renamed variable cannot be secret or live elsewhere.
pub const RENAME_NOTE: &str =
    "A renamed variable stays in this request: save the rename first, then change where it lives";

/// Why a rename onto a name the request already uses is refused.
pub const RENAME_TAKEN: &str = "This request already has a variable with that name";

/// Why unchecking Secret with nothing typed is refused.
pub const TYPE_PLAIN_VALUE: &str =
    "Type the value to write in plain text: a secret's stored value is never shown here";

/// What a set of pending edits was made against: the tab, its collection, its folder chain and
/// the environment. Save writes only here.
#[derive(Debug, Clone)]
pub struct Target {
    /// The tab's entity id; `None` with no tab.
    pub tab: Option<u64>,
    /// The tab's title when the edits were made, for notes.
    pub title: String,
    pub root: PathBuf,
    pub env: Option<String>,
    /// Absolute directories, as `Place::Folder` indexes them.
    pub folders: Vec<PathBuf>,
}

impl Target {
    /// True when `now` is the same place: an edit made for one is right for the other.
    pub fn matches(&self, now: &Target) -> bool {
        self.tab == now.tab
            && self.root == now.root
            && self.env == now.env
            && self.folders == now.folders
    }

    fn name(&self) -> &str {
        if self.title.is_empty() {
            "another request"
        } else {
            &self.title
        }
    }

    /// Why an edit for `now` cannot join edits made for `self`, if it cannot.
    pub fn apply_block(&self, now: &Target) -> Option<String> {
        (!self.matches(now)).then(|| {
            format!(
                "The unsaved changes are for {} in {}: save or discard them first",
                self.name(),
                self.env.as_deref().unwrap_or("no environment")
            )
        })
    }
}

impl Snapshot {
    /// The target an edit made now would be bound to.
    pub fn target(&self, tab: Option<u64>) -> Target {
        Target {
            tab,
            title: self.title.clone(),
            root: self.root.clone(),
            env: self.env.as_ref().map(|e| e.name.clone()),
            folders: self.folders.iter().map(|f| f.dir.clone()).collect(),
        }
    }
}

/// Why Save cannot run now, if it cannot. Edits are written only to the place they were made
/// for, and only while that request is in front: a folder index or an environment means nothing
/// for another request. Environment writes also need the environment loaded: a loading
/// environment is a partial snapshot, and writing it would drop every value it does not hold.
pub fn save_block(
    edits: &[Edit],
    target: &Target,
    now: &Target,
    tab_open: bool,
    loaded: bool,
) -> Option<String> {
    let name = target.name();
    if !tab_open {
        return Some(format!(
            "{name} was closed: these changes cannot be saved, discard them"
        ));
    }
    if target.tab != now.tab {
        return Some(format!(
            "These changes are for {name}: bring it to the front to save them, or discard them"
        ));
    }
    if target.root != now.root || target.folders != now.folders {
        return Some(format!(
            "{name} moved since these changes were made: discard them and make them again"
        ));
    }
    if !edits.iter().any(touches_env) {
        return None;
    }
    match (target.env.as_deref(), now.env.as_deref()) {
        (Some(want), Some(now)) if want != now => Some(format!(
            "These edits are for {want}: switch back to {want} to save them, or discard them"
        )),
        (Some(want), None) => Some(format!(
            "These edits are for {want}: select {want} to save them, or discard them"
        )),
        _ if !loaded => Some(format!(
            "{} is still loading: save again in a moment",
            now.env.as_deref().unwrap_or("The environment")
        )),
        _ => None,
    }
}

/// The pending edit for `name`, found by its original or its new name.
pub fn find_pending<'a>(pending: &'a [Edit], name: &str) -> Option<&'a Edit> {
    pending.iter().find(|e| e.key() == name || e.name == name)
}

/// Add `edit`, replacing any pending edit for the same original name.
pub fn merge_pending(pending: &mut Vec<Edit>, edit: Edit) {
    pending.retain(|e| e.key() != edit.key());
    pending.push(edit);
}

/// The layer an edit writes, in words for a note.
fn layer_name(edit: &Edit) -> &'static str {
    match edit.place {
        Place::Environment => "the environment",
        Place::Request => "the request",
        Place::Folder(_) => "a folder",
        Place::Collection => "the collection",
    }
}

/// Add a removal, or say why not. A removal never replaces a pending edit for the same name
/// that targets another layer: the pending edit would be lost without a word.
pub fn merge_removal(pending: &mut Vec<Edit>, edit: Edit) -> Result<(), String> {
    if let Some(old) = pending.iter().find(|e| e.key() == edit.key())
        && old.place != edit.place
    {
        return Err(format!(
            "{} already has an unsaved change for {}: save or discard it first",
            edit.key(),
            layer_name(old)
        ));
    }
    merge_pending(pending, edit);
    Ok(())
}

/// The edit panel's choices. Every change goes through [`Form::settle`], the one rule that
/// decides what may be checked, so the panel can never hold a combination Save would misplace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Form {
    pub secret: bool,
    pub place: Place,
    pub plain_confirmed: bool,
    pub was_secret: bool,
    pub existing: Existing,
    /// The saved winner lives in a folder or the collection.
    pub shared: bool,
    /// The saved winner is a request variable and a folder or the collection sets the name too.
    pub shadowed: bool,
    /// Renaming this request variable.
    pub rename_from: Option<String>,
    /// Why Secret cannot be checked, if it cannot. Derived by `settle`.
    pub secret_lock: Option<&'static str>,
}

impl Form {
    /// The panel for a name whose saved winner comes from `winner`.
    pub fn open(
        secret: bool,
        place: Place,
        was_secret: bool,
        existing: Existing,
        winner: Option<&VarSource>,
        rename_from: Option<String>,
    ) -> Self {
        let f = Self {
            secret,
            place,
            plain_confirmed: false,
            was_secret,
            existing,
            shared: secret_lock(winner).is_some(),
            shadowed: existing.shadowed && matches!(winner, Some(VarSource::Request)),
            rename_from,
            secret_lock: None,
        };
        f.clone().settle(&f)
    }

    /// The rule, rerun on every change: the lock comes from the saved winner, a rename locks
    /// Secret off and the place to the request, a secret lives in the environment, and any
    /// change of Secret or place asks for the plain-text confirmation again.
    pub fn settle(mut self, prev: &Form) -> Self {
        let renaming = self.rename_from.is_some();
        self.secret_lock = if renaming {
            Some(RENAME_NOTE)
        } else if self.shared {
            Some(SHARED_SECRET_NOTE)
        } else if self.shadowed {
            Some(SHADOWED_SECRET_NOTE)
        } else {
            None
        };
        if self.secret_lock.is_some() {
            self.secret = false;
        }
        if renaming {
            self.place = Place::Request;
        } else if self.secret {
            self.place = Place::Environment;
        }
        if self.secret != prev.secret || self.place != prev.place {
            self.plain_confirmed = false;
        }
        self
    }

    fn change(&mut self, f: impl FnOnce(&mut Form)) {
        let mut next = self.clone();
        f(&mut next);
        *self = next.settle(self);
    }

    pub fn set_secret(&mut self, on: bool) {
        self.change(|f| f.secret = on);
    }

    pub fn set_place(&mut self, place: Place) {
        self.change(|f| f.place = place);
    }

    pub fn rename(&mut self, from: Option<String>) {
        self.change(|f| f.rename_from = from);
    }

    pub fn confirm_plain(&mut self) {
        self.plain_confirmed = true;
    }

    /// The removal of `name` from the environment: its secret if the environment keeps one,
    /// else its variable. Never a request removal, whatever place the panel shows.
    pub fn env_removal(
        &self,
        name: String,
        has_env: bool,
        request: &[String],
    ) -> Result<Edit, &'static str> {
        let edit = Edit {
            name,
            value: SecretValue::new(String::new()),
            secret: self.existing.env_secret,
            place: Place::Environment,
            delete: true,
            rename_from: None,
        }
        .normalised();
        edit.validate(has_env, request)?;
        Ok(edit)
    }

    /// The pending edit for the panel as it stands: `None` when nothing changes, or why there
    /// is none. A stored secret is never loaded into the panel, so its empty input means "keep
    /// it", and replacing it with a plain value, in any place (environment, request, folder or
    /// collection), needs that value typed.
    pub fn edit(
        &self,
        name: String,
        value: SecretValue,
        delete: bool,
        has_env: bool,
        request: &[String],
    ) -> Result<Option<Edit>, &'static str> {
        if !delete && needs_plain_confirm(self.was_secret, self.secret, self.plain_confirmed) {
            return Err("Confirm writing the value in plain text first");
        }
        let empty = value.expose().is_empty();
        if !delete && empty && self.existing.env_secret && self.rename_from.is_none() {
            if self.secret {
                return Ok(None);
            }
            return Err(TYPE_PLAIN_VALUE);
        }
        if let Some(why) = self.secret_lock.filter(|_| self.secret) {
            return Err(why);
        }
        let edit = Edit {
            name,
            value,
            secret: if delete {
                self.place != Place::Request && self.existing.env_secret
            } else {
                self.secret
            },
            place: match (delete, self.place) {
                (true, Place::Request) => Place::Request,
                (true, _) => Place::Environment,
                (false, p) => p,
            },
            delete,
            rename_from: self.rename_from.clone(),
        }
        .normalised();
        edit.validate(has_env, request)?;
        Ok(Some(edit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wisp_core::request::{Auth, KeyValue};

    const SECRET: &str = "s3cret-sentinel-9";

    fn var(n: &str, v: &str) -> Var {
        Var {
            name: n.into(),
            value: v.into(),
        }
    }

    fn snapshot() -> Snapshot {
        let request = Request {
            url: "{{host}}/{{token}}/{{nope}}".into(),
            headers: vec![KeyValue {
                name: "X".into(),
                value: "{{region}}".into(),
                enabled: true,
            }],
            vars: vec![var("region", "eu")],
            ..Request::default()
        };
        let folder = FolderDefaults {
            vars: vec![var("host", "folder-host")],
            headers: Vec::new(),
            auth: Auth::Inherit,
            order: Vec::new(),
        };
        let collection = CollectionDefaults {
            vars: vec![var("host", "coll-host"), var("spare", "x")],
            ..CollectionDefaults::default()
        };
        Snapshot {
            root: PathBuf::from("/r"),
            title: "Get user".into(),
            request,
            folders: vec![FolderSlot {
                name: "api".into(),
                dir: PathBuf::from("/r/api"),
                defaults: folder,
            }],
            collection,
            env: Some(Environment {
                name: "dev".into(),
                vars: vec![var("host", "env-host")],
                secrets: vec![var("token", SECRET)],
            }),
            store: Store::Keychain,
            unresolved: Vec::new(),
        }
    }

    fn rows() -> (Vec<RowView>, Vec<RowView>) {
        let s = snapshot();
        split_rows(&s.listing(), &s.labels())
    }

    fn find<'a>(rows: &'a [RowView], n: &str) -> &'a RowView {
        rows.iter().find(|r| r.name == n).unwrap()
    }

    #[test]
    fn the_rule_line_reads_exactly() {
        assert_eq!(
            RULE_LINE,
            "The closest value wins: request › folder › environment › collection"
        );
    }

    #[test]
    fn a_row_shows_the_winning_value_and_its_source_chip() {
        let (used, _) = rows();
        let host = find(&used, "host");
        assert_eq!(host.value, "folder-host");
        assert_eq!(host.chip, "api");
        assert_eq!(host.token, ChipToken::Folder);
        let region = find(&used, "region");
        assert_eq!(
            (region.chip.as_str(), region.token),
            ("request", ChipToken::Request)
        );
    }

    #[test]
    fn a_secret_row_is_masked_with_its_store() {
        let (used, _) = rows();
        let t = find(&used, "token");
        assert!(t.secret);
        assert_eq!(t.value, MASK);
        assert_eq!(t.store, Some("Keychain"));
        assert_eq!(t.chip, "dev");
        assert_eq!(t.token, ChipToken::Secret);
    }

    #[test]
    fn a_missing_name_is_a_missing_row() {
        let (used, _) = rows();
        let n = find(&used, "nope");
        assert!(n.missing);
        assert_eq!(n.value, "");
    }

    #[test]
    fn set_but_unused_names_are_split_out() {
        let (used, unused) = rows();
        assert!(used.iter().all(|r| r.name != "spare"));
        assert_eq!(unused.len(), 1);
        assert_eq!(unused[0].name, "spare");
    }

    #[test]
    fn an_expanded_row_lists_the_shadowed_layers_and_uses() {
        let (used, _) = rows();
        let host = find(&used, "host");
        let chips: Vec<_> = host.layers.iter().map(|l| l.chip.as_str()).collect();
        assert_eq!(chips, ["dev", "collection"]);
        assert_eq!(host.layers[0].text, "env-host");
        assert_eq!(host.used_at, ["URL"]);
    }

    #[test]
    fn a_shadowed_secret_is_masked() {
        let mut s = snapshot();
        s.request.vars.push(var("token", "request-token"));
        let (used, _) = split_rows(&s.listing(), &s.labels());
        let t = find(&used, "token");
        // The request wins; "token" is a credential name, so even its plain value is masked.
        assert_eq!((t.chip.as_str(), t.value.as_str()), ("request", MASK));
        assert_eq!(t.layers[0].text, MASK);
    }

    #[test]
    fn no_row_text_holds_the_secret() {
        let s = snapshot();
        let (used, unused) = split_rows(&s.listing(), &s.labels());
        let all = everything(s.env.as_ref().unwrap(), &s.labels());
        let text = format!("{used:?}{unused:?}{all:?}");
        assert!(!text.contains(SECRET), "{text}");
        assert!(text.contains(MASK));
    }

    #[test]
    fn show_everything_lists_variables_and_masked_secrets() {
        let s = snapshot();
        let all = everything(s.env.as_ref().unwrap(), &s.labels());
        assert_eq!(all.len(), 2);
        assert_eq!(find(&all, "host").value, "env-host");
        assert_eq!(find(&all, "token").value, MASK);
        assert!(find(&all, "token").secret);
    }

    #[test]
    fn a_secret_limits_the_choice_to_the_environment() {
        let c = place_choices(true, 2);
        assert_eq!(c.primary, [Place::Environment]);
        assert!(c.more.is_empty());
        assert_eq!(c.note, Some(SECRET_PLACE_NOTE));
        let c = place_choices(false, 2);
        assert_eq!(c.primary, [Place::Environment, Place::Request]);
        assert_eq!(
            c.more,
            [Place::Folder(0), Place::Folder(1), Place::Collection]
        );
        assert_eq!(c.note, None);
    }

    fn edit(secret: bool, place: Place) -> Edit {
        Edit {
            name: "k".into(),
            value: SecretValue::new(SECRET),
            secret,
            place,
            delete: false,
            rename_from: None,
        }
    }

    #[test]
    fn a_delete_removes_from_the_layer_it_names() {
        let mut e = edit(true, Place::Environment);
        e.delete = true;
        assert!(matches!(
            plan(&e, &Existing::default())[..],
            [Op::DeleteSecret { .. }]
        ));
        e.secret = false;
        assert!(matches!(
            plan(&e, &Existing::default())[..],
            [Op::RemoveEnvVar { .. }]
        ));
    }

    #[test]
    fn a_secret_edit_is_forced_into_the_environment() {
        let e = edit(true, Place::Collection).normalised();
        assert_eq!(e.place, Place::Environment);
    }

    #[test]
    fn plan_per_scope_choice() {
        let none = Existing::default();
        let plain = |p| plan(&edit(false, p), &none);
        assert!(matches!(
            plain(Place::Environment)[..],
            [Op::SetEnvVar { .. }]
        ));
        assert!(matches!(
            plain(Place::Request)[..],
            [Op::SetRequestVar { .. }]
        ));
        assert!(matches!(
            plain(Place::Folder(1))[..],
            [Op::SetFolderVar { folder: 1, .. }]
        ));
        assert!(matches!(
            plain(Place::Collection)[..],
            [Op::SetCollectionVar { .. }]
        ));
    }

    #[test]
    fn plain_to_secret_writes_the_store_first_and_removes_the_file_value_second() {
        let ex = Existing {
            env_var: true,
            ..Existing::default()
        };
        let ops = plan(&edit(true, Place::Request), &ex);
        assert!(matches!(ops[0], Op::SetSecret { .. }));
        assert!(matches!(ops[1], Op::RemoveEnvVar { .. }));
        assert_eq!(ops.len(), 2);
    }

    #[test]
    fn secret_to_plain_writes_the_file_first_and_deletes_the_secret_second() {
        let ex = Existing {
            env_secret: true,
            ..Existing::default()
        };
        let ops = plan(&edit(false, Place::Environment), &ex);
        assert!(matches!(ops[0], Op::SetEnvVar { .. }));
        assert!(matches!(ops[1], Op::DeleteSecret { .. }));
    }

    #[derive(Default)]
    struct Log {
        calls: Vec<String>,
        fail_on: Option<&'static str>,
    }

    impl Log {
        fn hit(&mut self, c: &str) -> Result<(), String> {
            self.calls.push(c.into());
            if self.fail_on == Some(c) {
                Err(format!("{c} failed"))
            } else {
                Ok(())
            }
        }
    }

    impl Backend for Log {
        fn set_secret(&mut self, _: &str, _: &SecretValue) -> Result<(), String> {
            self.hit("set_secret")
        }
        fn delete_secret(&mut self, _: &str) -> Result<(), String> {
            self.hit("delete_secret")
        }
        fn set_env_var(&mut self, _: &str, _: &str) -> Result<(), String> {
            self.hit("set_env_var")
        }
        fn remove_env_var(&mut self, _: &str) -> Result<(), String> {
            self.hit("remove_env_var")
        }
        fn set_folder_var(&mut self, _: usize, _: &str, _: &str) -> Result<(), String> {
            self.hit("set_folder_var")
        }
        fn set_collection_var(&mut self, _: &str, _: &str) -> Result<(), String> {
            self.hit("set_collection_var")
        }
        fn set_request_var(&mut self, _: &str, _: &str) -> Result<(), String> {
            self.hit("set_request_var")
        }
        fn remove_request_var(&mut self, _: &str) -> Result<(), String> {
            self.hit("remove_request_var")
        }
        fn rename_request_var(&mut self, _: &str, _: &str) -> Result<(), String> {
            self.hit("rename_request_var")
        }
    }

    #[test]
    fn plain_to_secret_runs_in_order() {
        let ex = Existing {
            env_var: true,
            ..Existing::default()
        };
        let mut log = Log::default();
        let r = apply(&plan(&edit(true, Place::Environment), &ex), &mut log);
        assert_eq!(
            r,
            Applied {
                done: 2,
                error: None
            }
        );
        assert_eq!(log.calls, ["set_secret", "remove_env_var"]);
    }

    #[test]
    fn a_failed_secret_write_stops_before_the_plain_value_is_removed() {
        let ex = Existing {
            env_var: true,
            ..Existing::default()
        };
        let mut log = Log {
            fail_on: Some("set_secret"),
            ..Log::default()
        };
        let r = apply(&plan(&edit(true, Place::Environment), &ex), &mut log);
        assert_eq!(r.done, 0);
        assert_eq!(r.error.as_deref(), Some("set_secret failed"));
        assert_eq!(log.calls, ["set_secret"], "the plain value must stay");
    }

    #[test]
    fn unchecking_secret_asks_first_and_names_the_file() {
        assert!(needs_plain_confirm(true, false, false));
        assert!(!needs_plain_confirm(true, false, true));
        assert!(!needs_plain_confirm(false, false, false));
        assert!(!needs_plain_confirm(true, true, false));
        let folders = ["api".to_string()];
        assert_eq!(
            plain_confirm(&place_file(Place::Environment, "dev", &folders)),
            "This value will be written to environments/dev.toml in plain text"
        );
        assert_eq!(
            place_file(Place::Folder(0), "dev", &folders),
            "api/folder.toml"
        );
    }

    #[test]
    fn validation_catches_blank_names_and_a_missing_environment() {
        let mut e = edit(false, Place::Request);
        e.name = "  ".into();
        assert!(e.clone().normalised().validate(true, &[]).is_err());
        let e = edit(true, Place::Environment);
        assert!(e.validate(false, &[]).is_err());
        assert!(e.validate(true, &[]).is_ok());
        assert!(edit(false, Place::Request).validate(false, &[]).is_ok());
    }

    #[test]
    fn the_store_line_and_mixed_state() {
        assert_eq!(
            store_line("dev", &Store::Mixed.text(None)),
            "Secrets in dev are kept in: mixed"
        );
        assert_eq!(Store::Keychain.text(None), "Keychain");
        assert_eq!(Store::of(None), Store::Other);
    }

    #[test]
    fn set_var_replaces_or_appends() {
        let mut v = vec![var("a", "1")];
        set_var(&mut v, "a", "2");
        set_var(&mut v, "b", "3");
        assert_eq!(v, vec![var("a", "2"), var("b", "3")]);
        remove_var(&mut v, "a");
        assert_eq!(v, vec![var("b", "3")]);
    }

    #[test]
    fn a_pending_edit_debug_never_prints_the_value() {
        let e = edit(true, Place::Environment);
        let ops = plan(&e, &Existing::default());
        assert!(!format!("{e:?}{ops:?}").contains(SECRET));
    }

    // ---- review round 2: the save path ----

    fn target(tab: u64, env: &str, folders: &[&str]) -> Target {
        Target {
            tab: Some(tab),
            title: "Get user".into(),
            root: PathBuf::from("/c"),
            env: Some(env.into()),
            folders: folders
                .iter()
                .map(|f| PathBuf::from("/c").join(f))
                .collect(),
        }
    }

    /// f-dwt0: edits are saved only to the request, folders and environment they were made for.
    #[test]
    fn save_is_blocked_unless_the_target_is_in_front() {
        let folder = vec![edit(false, Place::Folder(0))];
        let t = target(1, "dev", &["api"]);
        assert_eq!(save_block(&folder, &t, &t.clone(), true, true), None);
        let other_tab = target(2, "dev", &["billing"]);
        let m = save_block(&folder, &t, &other_tab, true, true).unwrap();
        assert!(m.contains("Get user") && m.contains("front"), "{m}");
        // Same tab, but its folder chain changed (the request moved).
        let moved = target(1, "dev", &["billing"]);
        assert!(save_block(&folder, &t, &moved, true, true).is_some());
        // Same tab, another collection.
        let mut other_root = t.clone();
        other_root.root = PathBuf::from("/d");
        assert!(save_block(&folder, &t, &other_root, true, true).is_some());
        // f-btzg: a closed tab can never be saved to.
        let m = save_block(&folder, &t, &t.clone(), false, true).unwrap();
        assert!(m.contains("closed"), "{m}");
        // Environment edits also need the same environment, loaded.
        let env = vec![edit(false, Place::Environment)];
        assert!(save_block(&env, &t, &target(1, "prod", &["api"]), true, true).is_some());
        assert!(save_block(&env, &t, &t.clone(), true, false).is_some());
        assert_eq!(save_block(&env, &t, &t.clone(), true, true), None);
        // A folder edit does not wait for the environment.
        assert_eq!(save_block(&folder, &t, &t.clone(), true, false), None);
        // Apply refuses to mix targets.
        assert!(t.apply_block(&other_tab).is_some());
        assert!(t.apply_block(&target(1, "prod", &["api"])).is_some());
        assert_eq!(t.apply_block(&t.clone()), None);
    }

    fn form(winner: Option<VarSource>) -> Form {
        Form::open(
            false,
            Place::Request,
            false,
            Existing {
                request_var: true,
                ..Existing::default()
            },
            winner.as_ref(),
            None,
        )
    }

    /// f-n8nj: a rename locks Secret off and the place to the request; nothing can make a
    /// renamed variable secret.
    #[test]
    fn a_rename_cannot_be_secret() {
        let mut f = form(Some(VarSource::Request));
        f.set_secret(true);
        assert!(f.secret, "a request variable can be made secret");
        f.rename(Some("api_token".into()));
        assert!(!f.secret);
        assert_eq!(f.place, Place::Request);
        assert_eq!(f.secret_lock, Some(RENAME_NOTE));
        f.set_secret(true);
        f.set_place(Place::Environment);
        assert!(!f.secret);
        assert_eq!(f.place, Place::Request);
        let e = f
            .edit("tok2".into(), SecretValue::new(SECRET), false, true, &[])
            .unwrap()
            .unwrap();
        assert_eq!(
            plan(&e, &Existing::default()),
            vec![
                Op::RenameRequestVar {
                    from: "api_token".into(),
                    to: "tok2".into()
                },
                Op::SetRequestVar {
                    name: "tok2".into(),
                    value: SECRET.into()
                },
            ]
        );
        // An edit built some other way is refused, and plan never renames it.
        let bad = Edit {
            name: "tok2".into(),
            value: SecretValue::new(SECRET),
            secret: true,
            place: Place::Environment,
            delete: false,
            rename_from: Some("api_token".into()),
        };
        assert_eq!(bad.validate(true, &[]), Err(RENAME_NOTE));
        assert!(
            plan(&bad, &Existing::default())
                .iter()
                .all(|op| !matches!(op, Op::RenameRequestVar { .. } | Op::SetRequestVar { .. }))
        );
    }

    /// f-8jtj and f-9yq6: the lock comes from the saved winner, and any change of Secret or
    /// place asks for the plain-text confirmation again.
    #[test]
    fn the_form_rule_holds_on_every_change() {
        let mut f = form(Some(VarSource::Folder(0)));
        f.set_place(Place::Folder(0));
        f.set_secret(true);
        assert!(!f.secret);
        assert_eq!(f.secret_lock, Some(SHARED_SECRET_NOTE));
        let mut f = Form::open(
            true,
            Place::Environment,
            true,
            Existing::default(),
            Some(&VarSource::Secret),
            None,
        );
        f.set_secret(false);
        assert!(
            f.edit("k".into(), SecretValue::new(""), false, true, &[])
                .is_err()
        );
        f.confirm_plain();
        assert!(f.plain_confirmed);
        f.set_place(Place::Collection);
        assert!(!f.plain_confirmed, "a new file needs a new confirmation");
        assert!(
            f.edit("k".into(), SecretValue::new(""), false, true, &[])
                .is_err()
        );
    }

    fn run_on(request: &[Var], edits: &[Edit]) -> Vec<Var> {
        let mut vars = request.to_vec();
        for e in edits {
            let ex = Existing {
                request_var: vars.iter().any(|v| v.name == e.name),
                ..Existing::default()
            };
            for op in plan(e, &ex) {
                match op {
                    Op::SetRequestVar { name, value } => set_var(&mut vars, &name, &value),
                    Op::RemoveRequestVar { name } => remove_var(&mut vars, &name),
                    Op::RenameRequestVar { from, to } => rename_var(&mut vars, &from, &to),
                    _ => panic!("not a request op: {op:?}"),
                }
            }
        }
        vars
    }

    fn reedit(pending: &[Edit], opened: &str, value: &str) -> Edit {
        let p = find_pending(pending, opened).expect("found by either name");
        Edit {
            name: p.name.clone(),
            value: SecretValue::new(value),
            secret: false,
            place: Place::Request,
            delete: false,
            rename_from: p.rename_from.clone(),
        }
        .normalised()
    }

    /// I4: a rename a→b then an edit of b keeps the rename; an edit of a does not re-create a.
    #[test]
    fn a_rename_composes_with_later_edits() {
        let request = [var("a", "1"), var("c", "3")];
        let rename = Edit {
            name: "b".into(),
            value: SecretValue::new("1"),
            secret: false,
            place: Place::Request,
            delete: false,
            rename_from: Some("a".into()),
        };
        for opened in ["b", "a"] {
            let mut pending = vec![rename.clone()];
            let e = reedit(&pending, opened, "2");
            merge_pending(&mut pending, e);
            assert_eq!(pending.len(), 1, "opened {opened}");
            assert_eq!(
                run_on(&request, &pending),
                vec![var("b", "2"), var("c", "3")],
                "opened {opened}"
            );
        }
        // Renaming back to the original name is a plain edit.
        let back = Edit {
            name: "a".into(),
            ..rename.clone()
        }
        .normalised();
        assert_eq!(back.rename_from, None);
        assert_eq!(back.key(), "a");
    }

    /// f-fky8: a rename onto a name the request already uses is refused, at Apply and at Save.
    #[test]
    fn a_rename_onto_a_used_name_is_refused() {
        let e = Edit {
            name: "a".into(),
            value: SecretValue::new("3"),
            secret: false,
            place: Place::Request,
            delete: false,
            rename_from: Some("b".into()),
        };
        let names = vec!["a".to_string(), "b".to_string()];
        assert_eq!(e.validate(true, &names), Err(RENAME_TAKEN));
        assert_eq!(e.validate(true, &["b".to_string()]), Ok(()));
        let mut f = form(Some(VarSource::Request));
        f.rename(Some("b".into()));
        assert_eq!(
            f.edit("a".into(), SecretValue::new("3"), false, true, &names),
            Err(RENAME_TAKEN)
        );
        // At Save: nothing is written.
        let mut log = Log::default();
        let r = run_edits(&[e], None, &[var("a", "1"), var("b", "2")], &[], &mut log);
        assert_eq!(r.saved, 0);
        assert!(r.error.is_some());
        assert!(log.calls.is_empty());
    }

    /// f-pzd7 in the model: an empty input keeps a stored secret, and replacing it with a plain
    /// value needs a typed value.
    #[test]
    fn an_empty_input_never_blanks_a_stored_secret() {
        let ex = Existing {
            env_secret: true,
            ..Existing::default()
        };
        let mut f = Form::open(
            true,
            Place::Environment,
            true,
            ex,
            Some(&VarSource::Secret),
            None,
        );
        let empty = || SecretValue::new("");
        assert_eq!(f.edit("k".into(), empty(), false, true, &[]), Ok(None));
        f.set_secret(false);
        f.confirm_plain();
        assert_eq!(
            f.edit("k".into(), empty(), false, true, &[]),
            Err(TYPE_PLAIN_VALUE)
        );
        assert!(
            f.edit("k".into(), SecretValue::new("v"), false, true, &[])
                .unwrap()
                .is_some()
        );
        // Removing still works.
        assert!(
            f.edit("k".into(), empty(), true, true, &[])
                .unwrap()
                .is_some()
        );
        // f-j9pj: the same in every place.
        for place in [Place::Request, Place::Folder(0), Place::Collection] {
            f.set_place(place);
            f.confirm_plain();
            assert_eq!(
                f.edit("k".into(), empty(), false, true, &[]),
                Err(TYPE_PLAIN_VALUE),
                "{place:?}"
            );
        }
    }

    /// f-zgw8: a request variable whose name a folder or the collection also sets cannot be
    /// made secret, and the note never says the collection beats the environment.
    #[test]
    fn secret_is_locked_when_a_folder_or_collection_sets_the_name() {
        let mut s = snapshot();
        s.request.vars.push(var("host", "r"));
        // Folder and collection both set `host`.
        assert!(s.existing("host").shadowed);
        // Only the collection sets `spare`.
        s.request.vars.push(var("spare", "r"));
        assert!(s.existing("spare").shadowed);
        s.request.vars.push(var("solo", "r"));
        assert!(!s.existing("solo").shadowed);
        for name in ["host", "spare"] {
            let mut f = Form::open(
                false,
                Place::Request,
                false,
                s.existing(name),
                Some(&VarSource::Request),
                None,
            );
            f.set_secret(true);
            assert!(!f.secret, "{name}");
            assert_eq!(f.secret_lock, Some(SHADOWED_SECRET_NOTE));
        }
        let mut f = Form::open(
            false,
            Place::Request,
            false,
            s.existing("solo"),
            Some(&VarSource::Request),
            None,
        );
        f.set_secret(true);
        assert!(f.secret);
        assert!(!SHADOWED_SECRET_NOTE.contains("wins") && !SHADOWED_SECRET_NOTE.contains("beats"));
    }

    /// f-nq6w: a removal never replaces a pending edit for another layer, in either order.
    #[test]
    fn a_removal_for_another_layer_never_replaces_a_pending_edit() {
        let set_req = Edit {
            name: "k".into(),
            value: SecretValue::new("v"),
            secret: false,
            place: Place::Request,
            delete: false,
            rename_from: None,
        };
        let remove_env = Edit {
            name: "k".into(),
            value: SecretValue::new(""),
            secret: false,
            place: Place::Environment,
            delete: true,
            rename_from: None,
        };
        let mut p = vec![set_req.clone()];
        let e = merge_removal(&mut p, remove_env.clone()).unwrap_err();
        assert!(
            e.contains("k already has an unsaved change for the request"),
            "{e}"
        );
        assert_eq!(p, vec![set_req.clone()]);
        let mut p = vec![remove_env.clone()];
        let remove_req = Edit {
            place: Place::Request,
            ..remove_env.clone()
        };
        let e = merge_removal(&mut p, remove_req.clone()).unwrap_err();
        assert!(e.contains("the environment"), "{e}");
        assert_eq!(p, vec![remove_env.clone()]);
        // The same layer replaces; a panel Apply still replaces whatever is there.
        let mut p = vec![set_req.clone()];
        merge_removal(&mut p, remove_req.clone()).unwrap();
        assert_eq!(p, vec![remove_req]);
        let mut p = vec![set_req];
        merge_pending(&mut p, remove_env.clone());
        assert_eq!(p, vec![remove_env]);
    }

    /// f-ncnw: the run says which edits wrote request ops.
    #[test]
    fn run_edits_reports_which_edits_wrote_request_ops() {
        let edits = [
            edit(false, Place::Collection),
            edit(false, Place::Request),
            edit(false, Place::Collection),
        ];
        let mut log = Log::default();
        let r = run_edits(&edits, None, &[], &[], &mut log);
        assert_eq!(r.saved, 3);
        assert_eq!(r.request_edits, vec![1]);
    }
}
