//! Shared measuring helpers for the Stage 0 prototypes.
pub mod html;
pub mod richtext;

use std::time::Duration;

/// Physical memory footprint in MB (what Activity Monitor shows) and CPU seconds used so far.
pub fn usage() -> (f64, f64) {
    unsafe {
        let mut info: libc::rusage_info_v4 = std::mem::zeroed();
        let r = libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V4, &mut info as *mut _ as *mut _);
        assert_eq!(r, 0, "proc_pid_rusage failed");
        // CPU times are in mach ticks on Apple silicon.
        let mut tb: libc::mach_timebase_info = std::mem::zeroed();
        libc::mach_timebase_info(&mut tb);
        let ns = (info.ri_user_time + info.ri_system_time) as f64 * tb.numer as f64 / tb.denom as f64;
        (info.ri_phys_footprint as f64 / 1048576.0, ns / 1e9)
    }
}

pub fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// p50, p95, p99, max.
pub fn percentiles(mut v: Vec<f64>) -> String {
    if v.is_empty() {
        return "no samples".into();
    }
    v.sort_by(f64::total_cmp);
    let at = |p: f64| v[((v.len() - 1) as f64 * p) as usize];
    format!("p50 {:.2}  p95 {:.2}  p99 {:.2}  max {:.2} ms", at(0.5), at(0.95), at(0.99), at(1.0))
}
