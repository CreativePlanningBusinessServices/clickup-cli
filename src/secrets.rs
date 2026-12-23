use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::default_config_path;
use crate::error::CliError;

mod file;

pub use file::FileStore;

const STORE_ENV: &str = "CLICKUP_CLI_SECRET_STORE";

pub const KEYRING_SERVICE: &str = "clickup-cli";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum AccountSecrets {
    // The kind tag is what let this enum grow the OAuth variant without migrating
    // existing keychain entries.
    Token {
        token: String,
    },
    /// ClickUp OAuth app credentials plus the exchanged access token. ClickUp OAuth
    /// tokens don't expire and have no refresh token, so the client id/secret are kept
    /// only to let `account login` re-run the browser flow after a revocation.
    // kebab-case would render the variant as "o-auth"; pin the tag explicitly.
    #[serde(rename = "oauth")]
    OAuth {
        client_id: String,
        client_secret: String,
        access_token: String,
    },
}

/// Storage for per-alias account credentials.
///
/// Implementations should report failures as [`CliError::Auth`], which callers surface with the
/// auth exit code. A missing entry is never an error: `get` returns `Ok(None)` and `delete`
/// returns `Ok(())`, so callers can treat "nothing stored" as an ordinary state.
pub trait SecretStore: Send + Sync {
    /// Returns the stored credentials for `alias`, if any.
    ///
    /// # Errors
    ///
    /// Implementations should return an error if the store cannot be reached or read, or if an
    /// entry exists for `alias` but cannot be parsed. They should return `Ok(None)` when no entry
    /// exists.
    fn get(&self, alias: &str) -> Result<Option<AccountSecrets>, CliError>;
    /// Stores the credentials for `alias`, replacing any existing ones.
    ///
    /// # Errors
    ///
    /// Implementations should return an error if the credentials cannot be persisted, and must not
    /// report success unless a later `get` would return them.
    fn set(&self, alias: &str, secrets: &AccountSecrets) -> Result<(), CliError>;
    /// Deletes the credentials stored for `alias`.
    ///
    /// # Errors
    ///
    /// Implementations should return an error if the store cannot be reached or an existing entry
    /// cannot be removed. They should return `Ok(())` when there is nothing to delete.
    fn delete(&self, alias: &str) -> Result<(), CliError>;
}

/// Opens the store selected by `CLICKUP_CLI_SECRET_STORE`: the OS credential store by default, or
/// unencrypted owner-only files next to the config file when it is `file`.
///
/// # Errors
///
/// Returns [`CliError::Usage`] if the variable holds anything else or the config directory cannot
/// be determined, and [`CliError::Auth`] if the OS credential store is selected on a platform
/// that has none.
pub fn open_store() -> Result<Box<dyn SecretStore>, CliError> {
    let choice = std::env::var(STORE_ENV).ok();
    store_for(choice.as_deref(), &default_config_path()?)
}

fn store_for(choice: Option<&str>, config_path: &Path) -> Result<Box<dyn SecretStore>, CliError> {
    match choice.map(str::trim) {
        None | Some("" | "keyring") => {
            KeyringStore::check_available()?;
            Ok(Box::new(KeyringStore))
        }
        Some("file") => Ok(Box::new(FileStore::new(
            config_path.with_file_name("secrets"),
        ))),
        Some(other) => Err(CliError::Usage(format!(
            "unknown {STORE_ENV} value '{other}'; use 'keyring' or 'file'"
        ))),
    }
}

pub struct KeyringStore;

impl KeyringStore {
    /// Off macOS and Windows the keyring crate falls back to an in-memory mock, which would
    /// silently lose every credential when the process exits.
    fn check_available() -> Result<(), CliError> {
        if cfg!(any(target_os = "macos", windows)) {
            Ok(())
        } else {
            Err(CliError::Auth(format!(
                "no OS credential store on this platform; set {STORE_ENV}=file to keep \
                 credentials in unencrypted files that only you can read"
            )))
        }
    }

    fn entry(alias: &str) -> Result<keyring::Entry, CliError> {
        Self::check_available()?;
        keyring::Entry::new(KEYRING_SERVICE, alias).map_err(|keyring_error| {
            CliError::Auth(format!("keychain unavailable: {keyring_error}"))
        })
    }
}

impl SecretStore for KeyringStore {
    fn get(&self, alias: &str) -> Result<Option<AccountSecrets>, CliError> {
        match Self::entry(alias)?.get_password() {
            Ok(raw) => serde_json::from_str(&raw).map(Some).map_err(|parse_error| {
                CliError::Auth(format!("corrupt keychain entry '{alias}': {parse_error}"))
            }),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(keyring_error) => Err(CliError::Auth(format!(
                "keychain read failed: {keyring_error}"
            ))),
        }
    }

    fn set(&self, alias: &str, secrets: &AccountSecrets) -> Result<(), CliError> {
        let payload = serde_json::to_string(secrets).map_err(|serialize_error| {
            CliError::Auth(format!(
                "cannot serialize keychain entry: {serialize_error}"
            ))
        })?;
        Self::entry(alias)?
            .set_password(&payload)
            .map_err(|keyring_error| {
                CliError::Auth(format!("keychain write failed: {keyring_error}"))
            })
    }

    fn delete(&self, alias: &str) -> Result<(), CliError> {
        match Self::entry(alias)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(keyring_error) => Err(CliError::Auth(format!(
                "keychain delete failed: {keyring_error}"
            ))),
        }
    }
}

/// Test-only [`SecretStore`] implementation, shared by the unit tests across modules through the
/// `pub(crate)` re-export below.
#[cfg(test)]
mod memory {
    use std::collections::HashMap;
    use std::sync::{Mutex, MutexGuard};

    use super::{AccountSecrets, CliError, SecretStore};

    /// In-memory [`SecretStore`] for tests. Nothing is persisted and no operation fails.
    #[derive(Default)]
    pub struct MemoryStore {
        entries: Mutex<HashMap<String, AccountSecrets>>,
    }

    impl MemoryStore {
        // A poisoned lock means another thread panicked mid-operation, so panicking here too is
        // deliberate: it surfaces that failure instead of running on possibly inconsistent state.
        fn entries(&self) -> MutexGuard<'_, HashMap<String, AccountSecrets>> {
            self.entries
                .lock()
                .expect("in-memory secret store lock is poisoned")
        }
    }

    impl SecretStore for MemoryStore {
        fn get(&self, alias: &str) -> Result<Option<AccountSecrets>, CliError> {
            Ok(self.entries().get(alias).cloned())
        }

        fn set(&self, alias: &str, secrets: &AccountSecrets) -> Result<(), CliError> {
            self.entries().insert(alias.into(), secrets.clone());
            Ok(())
        }

        fn delete(&self, alias: &str) -> Result<(), CliError> {
            self.entries().remove(alias);
            Ok(())
        }
    }
}

#[cfg(test)]
pub(crate) use memory::MemoryStore;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn account_secrets_serialize_with_kind_tag() {
        let secrets = AccountSecrets::Token {
            token: "pk_123".into(),
        };
        let value = serde_json::to_value(&secrets).unwrap();
        assert_eq!(value, json!({"kind": "token", "token": "pk_123"}));

        let round_tripped: AccountSecrets = serde_json::from_value(value).unwrap();
        assert_eq!(round_tripped, secrets);
    }

    #[test]
    fn oauth_secrets_serialize_with_kind_tag() {
        let secrets = AccountSecrets::OAuth {
            client_id: "ABC123".into(),
            client_secret: "shh".into(),
            access_token: "oauth_token_value".into(),
        };
        let value = serde_json::to_value(&secrets).unwrap();
        assert_eq!(
            value,
            json!({
                "kind": "oauth",
                "client_id": "ABC123",
                "client_secret": "shh",
                "access_token": "oauth_token_value",
            })
        );

        let round_tripped: AccountSecrets = serde_json::from_value(value).unwrap();
        assert_eq!(round_tripped, secrets);
    }

    #[test]
    fn memory_store_set_get_delete_round_trip() {
        let store = MemoryStore::default();
        let secrets = AccountSecrets::Token {
            token: "pk_abc".into(),
        };
        store.set("prod", &secrets).unwrap();
        assert_eq!(store.get("prod").unwrap(), Some(secrets));

        store.delete("prod").unwrap();
        assert_eq!(store.get("prod").unwrap(), None);
    }

    #[test]
    fn memory_store_get_missing_alias_is_none() {
        let store = MemoryStore::default();
        assert_eq!(store.get("absent").unwrap(), None);
    }

    #[test]
    fn delete_missing_alias_is_ok() {
        let store = MemoryStore::default();
        assert!(store.delete("absent").is_ok());
    }
}

#[cfg(test)]
mod store_selection_tests {
    use super::*;

    #[test]
    fn file_keeps_entries_next_to_the_config_file() {
        let directory = tempfile::tempdir().unwrap();
        let store = store_for(Some("file"), &directory.path().join("config.toml")).unwrap();
        assert!(store.get("prod").unwrap().is_none());
        store
            .set(
                "prod",
                &AccountSecrets::Token {
                    token: "pk_1".into(),
                },
            )
            .unwrap();
        assert!(directory.path().join("secrets/prod.json").is_file());
    }

    #[test]
    fn an_unknown_store_is_a_usage_error() {
        let chosen = store_for(Some("vault"), Path::new("config.toml"));
        assert!(matches!(chosen, Err(CliError::Usage(_))));
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    #[test]
    fn the_default_is_refused_where_credentials_would_be_lost() {
        let Err(CliError::Auth(message)) = store_for(None, Path::new("config.toml")) else {
            panic!("expected an auth error");
        };
        assert!(message.contains("CLICKUP_CLI_SECRET_STORE=file"));
    }
}
