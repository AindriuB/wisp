//! Where the Variables view's writes go: the existing storage and vault calls, one per op.
//!
//! Runs off the UI thread. Request variables are not written here: they are collected and
//! applied to the tab draft afterwards, so they save with the request.

use std::path::PathBuf;

use wisp_core::request::{CollectionDefaults, Environment, FolderDefaults};
use wisp_storage::collection::{save_collection_defaults, save_folder_defaults};
use wisp_storage::data_dir::DataDir;
use wisp_storage::environment::save_environment_locked;
use wisp_storage::vault::{SecretValue, VaultCtx};

use super::model::{Backend, Store, remove_var, set_var};
use crate::vault::{self, EnvAction, OpEnv, Outcome, SharedStores};

/// Everything the writes need, owned so it can move to a background task.
pub struct StoreBackend {
    pub root: PathBuf,
    /// The active environment as loaded. In keychain mode only its plain vars are saved.
    pub env: Option<Environment>,
    pub store: Store,
    pub data: Option<DataDir>,
    pub stores: SharedStores,
    /// Absolute directory and defaults of each folder, as `Snapshot::folders`.
    pub folders: Vec<(PathBuf, FolderDefaults)>,
    pub collection: CollectionDefaults,
    /// Request variables to apply to the tab draft, in order.
    pub request_vars: Vec<(String, String)>,
}

pub const NEED_BIND: &str =
    "Keychain secrets are not enabled for this collection: use \"Enable keychain secrets…\" first";

fn not_writable(store: Store) -> String {
    match store {
        Store::Unbound => NEED_BIND.into(),
        _ => "Secrets cannot be written while the environment's secrets are not loaded".into(),
    }
}

impl StoreBackend {
    fn env_mut(&mut self) -> Result<&mut Environment, String> {
        self.env
            .as_mut()
            .ok_or_else(|| "Select an environment first".to_string())
    }

    fn ctx(&self) -> Result<VaultCtx, String> {
        self.data
            .clone()
            .map(VaultCtx::new)
            .ok_or_else(|| "The data directory is unknown: nothing was saved".to_string())
    }

    /// Save the environment's file(s). Keychain mode never passes a secret to the file writer.
    fn save_env(&self) -> Result<(), String> {
        let env = self.env.as_ref().ok_or("Select an environment first")?;
        let ctx = self.ctx()?;
        let to_save = if self.store == Store::File {
            env.clone()
        } else {
            Environment {
                name: env.name.clone(),
                vars: env.vars.clone(),
                secrets: Vec::new(),
            }
        };
        save_environment_locked(&self.root, &to_save, &ctx)
            .map_err(|e| vault::save_failure_notice(&e))
    }

    fn run_vault(&self, action: &EnvAction) -> Result<(), String> {
        let env = self.env.as_ref().ok_or("Select an environment first")?;
        let outcome = vault::run(
            action,
            &OpEnv {
                root: &self.root,
                env: &env.name,
                data: self.data.as_ref(),
                stores: &*self.stores,
            },
        );
        match outcome {
            Outcome::Done(_) => Ok(()),
            Outcome::Notice(t) => Err(t),
            Outcome::NeedBind => Err(NEED_BIND.into()),
            _ => Err("Not saved: the keychain needs attention; see Secret storage".into()),
        }
    }
}

impl Backend for StoreBackend {
    fn set_secret(&mut self, name: &str, value: &SecretValue) -> Result<(), String> {
        match self.store {
            Store::File => {
                set_var(&mut self.env_mut()?.secrets, name, value.expose());
                self.save_env()
            }
            Store::Keychain | Store::Mixed => self.run_vault(&EnvAction::SetValue {
                var: name.to_string(),
                value: value.clone(),
            }),
            s => Err(not_writable(s)),
        }
    }

    fn delete_secret(&mut self, name: &str) -> Result<(), String> {
        match self.store {
            Store::File => {
                remove_var(&mut self.env_mut()?.secrets, name);
                self.save_env()
            }
            Store::Keychain | Store::Mixed => self.run_vault(&EnvAction::DeleteValue {
                var: name.to_string(),
            }),
            s => Err(not_writable(s)),
        }
    }

    fn set_env_var(&mut self, name: &str, value: &str) -> Result<(), String> {
        set_var(&mut self.env_mut()?.vars, name, value);
        self.save_env()
    }

    fn remove_env_var(&mut self, name: &str) -> Result<(), String> {
        remove_var(&mut self.env_mut()?.vars, name);
        self.save_env()
    }

    fn set_folder_var(&mut self, folder: usize, name: &str, value: &str) -> Result<(), String> {
        let (dir, defaults) = self
            .folders
            .get_mut(folder)
            .ok_or_else(|| "That folder is no longer open".to_string())?;
        set_var(&mut defaults.vars, name, value);
        save_folder_defaults(dir, defaults).map_err(|e| format!("Not saved: {e}"))
    }

    fn set_collection_var(&mut self, name: &str, value: &str) -> Result<(), String> {
        if self.root.as_os_str().is_empty() {
            return Err("Open a collection first".into());
        }
        set_var(&mut self.collection.vars, name, value);
        save_collection_defaults(&self.root, &self.collection)
            .map_err(|e| format!("Not saved: {e}"))
    }

    fn set_request_var(&mut self, name: &str, value: &str) -> Result<(), String> {
        self.request_vars
            .push((name.to_string(), value.to_string()));
        Ok(())
    }
}
