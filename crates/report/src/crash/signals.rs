//! Minimal Unix fatal signal reports. Never replace another handler (including
//! Rust's stack overflow handler), collect a stack, or call the panic hook.
use super::About;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::sync::atomic::{AtomicPtr, Ordering};

struct Prepared {
    path: CString,
    head: String,
    pid: libc::pid_t,
}

static REPORT: AtomicPtr<Prepared> = AtomicPtr::new(std::ptr::null_mut());

pub(super) fn install(about: &About) {
    if std::fs::create_dir_all(&about.folder).is_err() {
        return;
    }
    let pid = std::process::id();
    let path = about.folder.join(format!("{:013}-{pid}-signal.txt", about.since));
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else { return };
    let prepared = Prepared { path, head: about.head.clone(), pid: pid as libc::pid_t };
    // Installed once. Keep immutable storage alive for the process lifetime.
    REPORT.store(Box::into_raw(Box::new(prepared)), Ordering::Release);
    for signal in [libc::SIGABRT, libc::SIGILL, libc::SIGFPE, libc::SIGBUS, libc::SIGSEGV] {
        // SAFETY: query the disposition first. The handler uses the one-argument ABI.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            if libc::sigaction(signal, std::ptr::null(), &mut action) != 0 || action.sa_sigaction != libc::SIG_DFL {
                continue;
            }
            libc::sigemptyset(&mut action.sa_mask);
            action.sa_flags = libc::SA_RESETHAND;
            action.sa_sigaction = fatal as *const () as usize;
            libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}

extern "C" fn fatal(signal: libc::c_int) {
    // SAFETY: only async-signal-safe calls. The published data is never freed.
    unsafe {
        if let Some(report) = REPORT.load(Ordering::Acquire).as_ref()
            && libc::getpid() == report.pid
        {
            record(report, signal);
        }
        // SA_RESETHAND restored the default disposition on entry.
        libc::raise(signal);
    }
}

fn record(report: &Prepared, signal: libc::c_int) {
    let message: &[u8] = match signal {
        libc::SIGABRT => b"Signal: SIGABRT\n",
        libc::SIGBUS => b"Signal: SIGBUS\n",
        libc::SIGFPE => b"Signal: SIGFPE\n",
        libc::SIGILL => b"Signal: SIGILL\n",
        _ => b"Signal: SIGSEGV\n",
    };
    // SAFETY: the path is NUL terminated and both buffers outlive write.
    unsafe {
        let fd = libc::open(report.path.as_ptr(), libc::O_CREAT | libc::O_EXCL | libc::O_WRONLY, 0o600 as libc::c_int);
        if fd >= 0 {
            libc::write(fd, report.head.as_ptr().cast(), report.head.len());
            libc::write(fd, message.as_ptr().cast(), message.len());
            libc::close(fd);
        }
    }
}

#[test]
fn signal_report_is_exclusive_and_contains_only_fixed_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("signal.txt");
    let report =
        Prepared { path: CString::new(path.as_os_str().as_bytes()).unwrap(), head: "Oxel test\n".into(), pid: 0 };
    record(&report, libc::SIGILL);
    record(&report, libc::SIGBUS);
    assert_eq!(std::fs::read_to_string(path).unwrap(), "Oxel test\nSignal: SIGILL\n");
}
