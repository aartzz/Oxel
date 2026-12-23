//! Signs in from the terminal and checks the saved tokens. Never prints a token.
//!
//! `oxel-login` signs in. `oxel-login check ID` reads the saved tokens back.

use std::{error::Error, io::Write, thread, time::Duration};

use github::{
    auth::{AuthClient, Poll, now},
    vault::{SystemVault, Vault},
};

#[derive(serde::Deserialize)]
struct User {
    id: u64,
    login: String,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [cmd, id] = &args[..]
        && cmd == "check"
    {
        let tokens = SystemVault.load(id.parse()?)?.ok_or("no saved sign-in for that id")?;
        let left = tokens.expires_at.map(|t| t.saturating_sub(now()) / 60);
        println!(
            "Keychain read works from a rebuilt program. Minutes left: {left:?}, can renew: {}",
            tokens.refresh.is_some()
        );
        return Ok(());
    }

    let client = AuthClient::default();
    let code = client.start(&[])?;
    println!("CODE {} at {}", code.user_code, code.verification_uri);
    std::io::stdout().flush()?;
    let mut wait = Duration::from_secs(code.interval);
    let tokens = loop {
        thread::sleep(wait);
        match client.poll(&code, wait)? {
            Poll::Done(tokens) => break tokens,
            Poll::Wait(next) => wait = next,
        }
    };
    let user: User = ureq::get("https://api.github.com/user")
        .header("Authorization", format!("Bearer {}", tokens.access))
        .header("User-Agent", "Oxel")
        .call()?
        .body_mut()
        .read_json()?;
    SystemVault.save(user.id, &tokens)?;
    println!(
        "SAVED {} (id {}), scopes: {}, can renew: {}",
        user.login,
        user.id,
        tokens.scopes,
        tokens.refresh.is_some()
    );
    Ok(())
}
