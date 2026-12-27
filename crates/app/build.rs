//! The commit that this program is built from, for reports and "Diagnostics", and its icon on Windows.

use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok().filter(|out| out.status.success())?;
    Some(String::from_utf8(out.stdout).ok()?.trim().to_owned()).filter(|text| !text.is_empty())
}

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    // Written at each commit and switch. Without git, as in an archive of the source, there is no commit to name.
    if let Some(log) = git(&["rev-parse", "--path-format=absolute", "--git-path", "logs/HEAD"])
        && std::path::Path::new(&log).exists()
    {
        println!("cargo::rerun-if-changed={log}");
    }
    let commit = git(&["rev-parse", "--short=10", "HEAD"]).unwrap_or_else(|| "unknown commit".into());
    println!("cargo::rustc-env=OXEL_COMMIT={commit}");
    // Intel builds can import @rpath/libswiftCoreMedia.dylib through Apple's media frameworks.
    if std::env::var("TARGET").as_deref() == Ok("x86_64-apple-darwin") {
        println!("cargo::rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
    }
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo::rerun-if-changed=../../assets/Oxel.ico");
        embed_resource::compile("../../assets/oxel.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
}
