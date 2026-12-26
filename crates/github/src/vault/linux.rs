//! The Secret Service, which GNOME Keyring and KWallet offer. Without one a sign-in lasts until the app ends:
//! it never goes into a plain file.

use std::{
    collections::HashMap,
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};

use async_io::block_on;
use oo7::{Keyring, dbus};

use super::*;

/// Used while the system has no Secret Service.
static MEMORY: LazyLock<MemoryVault> = LazyLock::new(MemoryVault::default);
static FORGETS: AtomicBool = AtomicBool::new(false);
/// It was there before. Then a failure isn't answered from memory: a renewed sign-in would be lost with the app,
/// and the one that was saved has ended.
static FOUND: AtomicBool = AtomicBool::new(false);

fn about(account: Option<u64>) -> HashMap<&'static str, String> {
    let mut about = HashMap::from([("service", SERVICE.to_string())]);
    about.extend(account.map(|id| ("account", id.to_string())));
    about
}

/// `None` if nothing on this system keeps secrets. One that is there but stays locked is an error.
async fn keyring() -> Result<Option<Keyring>, VaultError> {
    let keyring = match Keyring::host().await {
        Ok(keyring) => keyring,
        Err(oo7::Error::DBus(dbus::Error::ZBus(_) | dbus::Error::IO(_) | dbus::Error::NotFound(_)))
            if !FOUND.load(Ordering::Relaxed) =>
        {
            return Ok(None);
        }
        Err(e) => return Err(refused(e)),
    };
    FOUND.store(true, Ordering::Relaxed);
    keyring.unlock().await.map_err(refused)?;
    Ok(Some(keyring))
}

fn refused(error: oo7::Error) -> VaultError {
    VaultError::Keychain(error.to_string())
}

/// Asks the Secret Service, or the memory if there is none.
fn with<T>(
    ask: impl AsyncFnOnce(Keyring) -> Result<T, oo7::Error>,
    without: impl FnOnce(&MemoryVault) -> Result<T, VaultError>,
) -> Result<T, VaultError> {
    block_on(async {
        let Some(keyring) = keyring().await? else {
            FORGETS.store(true, Ordering::Relaxed);
            return without(&MEMORY);
        };
        FORGETS.store(false, Ordering::Relaxed);
        ask(keyring).await.map_err(refused)
    })
}

impl Vault for SystemVault {
    fn load(&self, account: u64) -> Result<Option<Tokens>, VaultError> {
        let found = with(
            async |keyring| match keyring.search_items(&about(Some(account))).await?.first() {
                Some(item) => Ok(Some(item.secret().await?)),
                None => Ok(None),
            },
            |memory| Ok(memory.load(account)?.and_then(|t| serde_json::to_vec(&t).ok()).map(oo7::Secret::blob)),
        )?;
        found.map(|secret| serde_json::from_slice(secret.as_bytes()).map_err(|_| VaultError::Corrupt)).transpose()
    }
    fn save(&self, account: u64, tokens: &Tokens) -> Result<(), VaultError> {
        let data = serde_json::to_vec(tokens).map_err(|_| VaultError::Corrupt)?;
        with(
            async |keyring| keyring.create_item("Oxel sign-in", &about(Some(account)), data, true).await,
            |memory| memory.save(account, tokens),
        )
    }
    fn delete(&self, account: u64) -> Result<(), VaultError> {
        with(async |keyring| keyring.delete(&about(Some(account))).await, |memory| memory.delete(account))
    }
    fn accounts(&self) -> Result<Vec<u64>, VaultError> {
        with(
            async |keyring| {
                let mut found = vec![];
                for item in keyring.search_items(&about(None)).await? {
                    let id = item.attributes().await?.get("account").and_then(|id| id.parse::<u64>().ok());
                    found.extend(id);
                }
                Ok(found)
            },
            |memory| memory.accounts(),
        )
    }
    fn forgets(&self) -> bool {
        FORGETS.load(Ordering::Relaxed)
    }
}
