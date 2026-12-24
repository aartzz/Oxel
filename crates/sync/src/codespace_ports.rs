//! What only `gh` can do with a codespace, because it needs a tunnel: its ports, and building it anew.

use gh::{Gh, GhError, LONG, Output};
use serde::Deserialize;

use crate::{Engine, Inner};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Audience {
    Private,
    Org,
    Public,
    #[serde(other)]
    Other,
}

impl Audience {
    pub fn words(self) -> &'static str {
        match self {
            Self::Private => "Only you",
            Self::Org => "Your organization",
            Self::Public => "Everyone with the address",
            Self::Other => "Not known",
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Org => "org",
            Self::Public => "public",
            // Never wider than asked for.
            Self::Private | Self::Other => "private",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Port {
    pub source_port: u16,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub browse_url: String,
    pub visibility: Audience,
}

type Answer<T> = async_channel::Receiver<Result<T, String>>;

impl Inner {
    fn gh_for_codespace(&self, account: u64, args: &[&str]) -> Result<Output, GhError> {
        let login = self.desk.login(account).ok_or_else(|| GhError::NotSignedIn("this account".into()))?;
        let gh: std::sync::Arc<Gh> = self.desk.find()?;
        let said = gh.run_for(LONG, args, None, &login)?;
        if said.worked() {
            return Ok(said);
        }
        Err(match said.why() {
            GhError::Failed(why) if why.contains("codespace\" scope") || why.contains("-s codespace") => {
                GhError::NeedsScope("codespace".into())
            }
            why => why,
        })
    }
}

impl Engine {
    fn ask_gh<T: Send + 'static>(
        &self,
        account: u64,
        args: Vec<String>,
        read: impl FnOnce(Output) -> Result<T, String> + Send + 'static,
    ) -> Answer<T> {
        let (tx, rx) = async_channel::bounded(1);
        self.spawn(move |inner| {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let said = inner.gh_for_codespace(account, &args).map_err(|e| e.to_string());
            let _ = tx.try_send(said.and_then(read));
        });
        rx
    }

    /// Only ask for one that runs: `gh` starts a stopped one, and that costs money.
    pub fn codespace_ports(&self, account: u64, name: &str) -> Answer<Vec<Port>> {
        let args = ["codespace", "ports", "-c", name, "--json", "browseUrl,label,sourcePort,visibility"];
        self.ask_gh(account, args.map(String::from).into(), |said| {
            serde_json::from_slice(&said.stdout).map_err(|_| "gh answered with something Oxel can't read".into())
        })
    }

    pub fn show_port_to(&self, account: u64, name: &str, port: u16, who: Audience) -> Answer<()> {
        let what = format!("{port}:{}", who.word());
        let args = ["codespace", "ports", "visibility", &what, "-c", name];
        self.ask_gh(account, args.map(String::from).into(), |_| Ok(()))
    }

    pub fn rebuild_codespace(&self, account: u64, name: &str) -> Answer<()> {
        self.ask_gh(account, ["codespace", "rebuild", "-c", name].map(String::from).into(), |_| Ok(()))
    }
}
