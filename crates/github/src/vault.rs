//! Where tokens live: the macOS Keychain, one item per account.

use crate::auth::Tokens;

pub const SERVICE: &str = "dev.oxel.Oxel";

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("the Keychain refused: {0}")]
    Keychain(String),
    #[error("the saved tokens are unreadable")]
    Corrupt,
}

/// `account` is GitHub's numeric user id, which survives a rename.
#[cfg(target_os = "macos")]
pub fn save(account: u64, tokens: &Tokens) -> Result<(), VaultError> {
    let data = serde_json::to_vec(tokens).map_err(|_| VaultError::Corrupt)?;
    security_framework::passwords::set_generic_password(SERVICE, &account.to_string(), &data)
        .map_err(|e| VaultError::Keychain(e.to_string()))
}

#[cfg(target_os = "macos")]
pub fn load(account: u64) -> Result<Option<Tokens>, VaultError> {
    const NOT_FOUND: i32 = -25300;
    match security_framework::passwords::get_generic_password(SERVICE, &account.to_string()) {
        Ok(data) => serde_json::from_slice(&data).map(Some).map_err(|_| VaultError::Corrupt),
        Err(e) if e.code() == NOT_FOUND => Ok(None),
        Err(e) => Err(VaultError::Keychain(e.to_string())),
    }
}
