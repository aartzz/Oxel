//! Patches from an address on github.com, to apply them in a clone.

use crate::Engine;
use github::ApiError;

impl Engine {
    /// The bytes behind an address of a pull request, a commit or a comparison. Only GitHub's API is asked.
    pub fn patch_at(
        &self,
        account: u64,
        address: String,
        most: usize,
    ) -> async_channel::Receiver<Result<Vec<u8>, String>> {
        let (tell, answer) = async_channel::bounded(1);
        let client = self.inner.client(account);
        std::thread::spawn(move || {
            let result = if github::patches::patch_path(&address).is_none() {
                Err("Only addresses of pull requests, commits and comparisons on https://github.com work.".into())
            } else {
                let client = client.ok_or(ApiError::SignedOut);
                client.and_then(|client| client.patch(&address, most)).map_err(|e| e.to_string())
            };
            let _ = tell.send_blocking(result);
        });
        answer
    }
}
