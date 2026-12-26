/// The system and its version, such as "macOS 27.0 (aarch64)".
pub fn system() -> String {
    let name = match std::env::consts::OS {
        "macos" => "macOS",
        "linux" => "Linux",
        "windows" => "Windows",
        other => other,
    };
    let version =
        version().filter(|v| v.len() < 60 && v.chars().all(|c| c.is_ascii_alphanumeric() || " .()-".contains(c)));
    let version = version.map(|v| format!(" {v}")).unwrap_or_default();
    format!("{name}{version} ({})", std::env::consts::ARCH)
}

#[cfg(target_os = "macos")]
fn version() -> Option<String> {
    let mut text = [0u8; 64];
    let mut len = text.len();
    // SAFETY: `len` is the size of `text`, and the name ends with a zero.
    let failed = unsafe {
        libc::sysctlbyname(
            c"kern.osproductversion".as_ptr(),
            text.as_mut_ptr().cast(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    let text = std::ffi::CStr::from_bytes_until_nul(&text).ok()?.to_str().ok()?;
    (failed == 0 && !text.is_empty()).then(|| text.to_owned())
}

#[cfg(target_os = "linux")]
fn version() -> Option<String> {
    let about = std::fs::read_to_string("/etc/os-release").ok()?;
    let name = about.lines().find_map(|line| line.strip_prefix("PRETTY_NAME="))?;
    Some(name.trim_matches('"').to_owned())
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn version() -> Option<String> {
    None
}
