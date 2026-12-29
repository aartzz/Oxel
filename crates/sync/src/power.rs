//! Whether there is power and a free connection for work that nobody is waiting for.

/// Below this share of the battery, pinned repositories wait.
const ENOUGH: u8 = 30;

/// What stands in the way of work in the background, in words.
pub(crate) fn obstacle() -> Option<&'static str> {
    if battery().is_some_and(|charge| charge < ENOUGH) {
        return Some("Waits for the charger");
    }
    costly().then_some("Waits for a connection that isn't a hotspot or in Low Data Mode")
}

/// Whether the computer is on its charger, or has no battery.
pub fn plugged_in() -> bool {
    battery().is_none()
}

/// Cached [`plugged_in`] (60 s TTL) for pointer prefetch. Call off the UI thread.
pub fn plugged_in_cached() -> bool {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    static CACHE: OnceLock<Mutex<Option<(Instant, bool)>>> = OnceLock::new();
    let cell = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cell.lock()
        && let Some((at, value)) = *guard
        && at.elapsed() < Duration::from_secs(60)
    {
        return value;
    }
    let value = plugged_in();
    if let Ok(mut guard) = cell.lock() {
        *guard = Some((Instant::now(), value));
    }
    value
}

/// The charge in percent while on battery.
#[cfg(target_os = "macos")]
fn battery() -> Option<u8> {
    let out = std::process::Command::new("/usr/bin/pmset").args(["-g", "batt"]).output().ok()?;
    read_pmset(&String::from_utf8_lossy(&out.stdout))
}

/// `None` when it prints that the charger is in, or nothing about a battery.
#[cfg(any(target_os = "macos", test))]
fn read_pmset(printed: &str) -> Option<u8> {
    if !printed.contains("'Battery Power'") {
        return None;
    }
    let (before, _) = printed.split_once('%')?;
    before.rsplit(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

#[cfg(target_os = "linux")]
fn battery() -> Option<u8> {
    let read = |dir: &std::path::Path, name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default();
    let supplies = std::fs::read_dir("/sys/class/power_supply").ok()?;
    supplies.flatten().map(|entry| entry.path()).find_map(|dir| {
        // Mice and headphones have batteries too, with the scope "Device".
        let ours = read(&dir, "type").trim() == "Battery" && read(&dir, "scope").trim() != "Device";
        (ours && read(&dir, "status").trim() == "Discharging").then(|| read(&dir, "capacity").trim().parse().ok())?
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn battery() -> Option<u8> {
    None
}

/// Whether the connection is a phone's, or the user asked for little data.
#[cfg(target_os = "macos")]
fn costly() -> bool {
    use std::ffi::c_void;
    use std::sync::{
        Once,
        atomic::{AtomicBool, Ordering},
    };

    #[link(name = "Network", kind = "framework")]
    unsafe extern "C" {
        fn nw_path_monitor_create() -> *mut c_void;
        fn nw_path_monitor_set_queue(monitor: *mut c_void, queue: *mut c_void);
        fn nw_path_monitor_set_update_handler(monitor: *mut c_void, handler: &block2::Block<dyn Fn(*mut c_void)>);
        fn nw_path_monitor_start(monitor: *mut c_void);
        fn nw_path_is_expensive(path: *mut c_void) -> bool;
        fn nw_path_is_constrained(path: *mut c_void) -> bool;
    }
    unsafe extern "C" {
        fn dispatch_queue_create(label: *const std::ffi::c_char, attributes: *const c_void) -> *mut c_void;
    }

    static WATCH: Once = Once::new();
    static COSTLY: AtomicBool = AtomicBool::new(false);
    WATCH.call_once(|| {
        let handler = block2::RcBlock::new(|path: *mut c_void| {
            // SAFETY: the system hands over a path that lives as long as this call.
            let costly = unsafe { nw_path_is_expensive(path) || nw_path_is_constrained(path) };
            COSTLY.store(costly, Ordering::Relaxed);
        });
        // SAFETY: the monitor and its queue are never released, so they outlive every call. The monitor copies
        // the block. All of this may be called from any thread.
        unsafe {
            let monitor = nw_path_monitor_create();
            if monitor.is_null() {
                return;
            }
            nw_path_monitor_set_queue(monitor, dispatch_queue_create(c"oxel.network".as_ptr(), std::ptr::null()));
            nw_path_monitor_set_update_handler(monitor, &handler);
            nw_path_monitor_start(monitor);
        }
        // The first answer comes right after the start.
        std::thread::sleep(std::time::Duration::from_millis(200));
    });
    COSTLY.load(Ordering::Relaxed)
}

#[cfg(not(target_os = "macos"))]
fn costly() -> bool {
    false
}

#[test]
fn the_charge_counts_only_on_battery() {
    let line = "-InternalBattery-0 (id=1)\t29%; discharging; 1:10 remaining present: true";
    assert_eq!(read_pmset(&format!("Now drawing from 'Battery Power'\n {line}")), Some(29));
    assert_eq!(read_pmset(&format!("Now drawing from 'AC Power'\n {line}")), None);
    assert_eq!(read_pmset(""), None);
}
