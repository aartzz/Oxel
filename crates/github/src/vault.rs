//! Where tokens live: the macOS Keychain, one item per account.

use std::{collections::HashMap, sync::Mutex};

use crate::auth::Tokens;

pub const SERVICE: &str = "dev.oxel.Oxel";

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("the Keychain refused: {0}")]
    Keychain(String),
    #[error("the saved sign-in is unreadable")]
    Corrupt,
}

/// `account` is GitHub's numeric user id, which survives a rename.
pub trait Vault: Send + Sync {
    fn load(&self, account: u64) -> Result<Option<Tokens>, VaultError>;
    fn save(&self, account: u64, tokens: &Tokens) -> Result<(), VaultError>;
    fn delete(&self, account: u64) -> Result<(), VaultError>;
    /// Every account with a saved sign-in. Finds them again after the cache was deleted.
    fn accounts(&self) -> Result<Vec<u64>, VaultError>;
}

/// Forgets everything when the app quits. For tests.
#[derive(Default)]
pub struct MemoryVault(Mutex<HashMap<u64, Tokens>>);

impl Vault for MemoryVault {
    fn load(&self, account: u64) -> Result<Option<Tokens>, VaultError> {
        Ok(self.0.lock().unwrap_or_else(|e| e.into_inner()).get(&account).cloned())
    }
    fn save(&self, account: u64, tokens: &Tokens) -> Result<(), VaultError> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(account, tokens.clone());
        Ok(())
    }
    fn delete(&self, account: u64) -> Result<(), VaultError> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(&account);
        Ok(())
    }
    fn accounts(&self) -> Result<Vec<u64>, VaultError> {
        Ok(self.0.lock().unwrap_or_else(|e| e.into_inner()).keys().copied().collect())
    }
}

/// The system's own store: Keychain, Credential Manager or Secret Service.
pub struct SystemVault;

#[cfg(target_os = "macos")]
mod system {
    use security_framework::{
        item::{ItemClass, ItemSearchOptions, Limit, Reference, SearchResult},
        passwords as keychain,
    };

    use super::*;

    const NOT_FOUND: i32 = -25300;
    /// `errSecInvalidOwnerEdit`: another program made the item.
    const NOT_OURS: i32 = -25244;

    /// The usual call deletes only what a program with the same signature made. A sign-in saved by
    /// `oxel-login`, or by a build signed another way, has to go too, and the older call does that.
    fn remove(service: &str, account: &str) -> Result<(), VaultError> {
        let refused = match keychain::delete_generic_password(service, account) {
            Ok(()) => return Ok(()),
            Err(e) if e.code() == NOT_FOUND => return Ok(()),
            Err(e) => e,
        };
        if refused.code() == NOT_OURS {
            let find = || {
                let mut query = ItemSearchOptions::new();
                query.class(ItemClass::generic_password()).service(service).account(account).load_refs(true).search()
            };
            for item in find().unwrap_or_default() {
                if let SearchResult::Ref(Reference::KeychainItem(item)) = item {
                    item.delete();
                }
            }
            // It doesn't say whether it worked.
            if find().is_err_and(|e| e.code() == NOT_FOUND) {
                return Ok(());
            }
        }
        Err(VaultError::Keychain(refused.to_string()))
    }

    impl Vault for SystemVault {
        fn load(&self, account: u64) -> Result<Option<Tokens>, VaultError> {
            match keychain::get_generic_password(SERVICE, &account.to_string()) {
                Ok(data) => serde_json::from_slice(&data).map(Some).map_err(|_| VaultError::Corrupt),
                Err(e) if e.code() == NOT_FOUND => Ok(None),
                Err(e) => Err(VaultError::Keychain(e.to_string())),
            }
        }
        fn save(&self, account: u64, tokens: &Tokens) -> Result<(), VaultError> {
            let data = serde_json::to_vec(tokens).map_err(|_| VaultError::Corrupt)?;
            keychain::set_generic_password(SERVICE, &account.to_string(), &data)
                .map_err(|e| VaultError::Keychain(e.to_string()))
        }
        fn delete(&self, account: u64) -> Result<(), VaultError> {
            remove(SERVICE, &account.to_string())
        }
        fn accounts(&self) -> Result<Vec<u64>, VaultError> {
            let found = ItemSearchOptions::new()
                .class(ItemClass::generic_password())
                .service(SERVICE)
                .load_attributes(true)
                .limit(Limit::All)
                .search();
            match found {
                Ok(items) => {
                    Ok(items.iter().filter_map(|item| item.simplify_dict()?.get("acct")?.parse().ok()).collect())
                }
                Err(e) if e.code() == NOT_FOUND => Ok(vec![]),
                Err(e) => Err(VaultError::Keychain(e.to_string())),
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use std::process::Command;

        use super::*;

        /// Run by hand with `cargo test -p github -- --ignored`. It uses the login Keychain, with
        /// an item of its own.
        #[test]
        #[ignore = "uses the login Keychain"]
        fn deletes_an_item_that_another_program_made() {
            let (service, account) = ("dev.oxel.test", "made-elsewhere");
            let made = Command::new("/usr/bin/security")
                .args(["add-generic-password", "-U", "-s", service, "-a", account, "-w", "dummy"])
                .status()
                .unwrap();
            assert!(made.success());
            let refused = keychain::delete_generic_password(service, account).unwrap_err();
            assert_eq!(refused.code(), NOT_OURS);
            remove(service, account).unwrap();
            remove(service, account).unwrap();
            let left = Command::new("/usr/bin/security")
                .args(["find-generic-password", "-s", service, "-a", account])
                .output()
                .unwrap();
            assert!(!left.status.success());
        }
    }
}

// Windows and Linux builds exist to keep the code portable. They can't save a sign-in yet.
#[cfg(not(target_os = "macos"))]
impl Vault for SystemVault {
    fn load(&self, _: u64) -> Result<Option<Tokens>, VaultError> {
        Ok(None)
    }
    fn save(&self, _: u64, _: &Tokens) -> Result<(), VaultError> {
        Err(VaultError::Keychain("saving a sign-in only works on macOS so far".into()))
    }
    fn delete(&self, _: u64) -> Result<(), VaultError> {
        Ok(())
    }
    fn accounts(&self) -> Result<Vec<u64>, VaultError> {
        Ok(vec![])
    }
}
