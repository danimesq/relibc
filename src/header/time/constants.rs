use crate::platform::types::{c_char, c_int, c_long, clockid_t};

// Keep platform clock IDs as direct public constants in this cbindgen root
// module. cbindgen needs to see each cfg-specific declaration here so its
// target_os mappings in cbindgen.globdefs.toml can emit the right C macros.
// Hiding these constants behind #[path] submodules and a glob re-export
// silently omitted CLOCK_REALTIME and CLOCK_MONOTONIC from generated time.h.

#[cfg(target_os = "linux")]
pub const CLOCK_REALTIME: c_int = 0;
#[cfg(target_os = "linux")]
pub const CLOCK_MONOTONIC: c_int = 1;
#[cfg(target_os = "linux")]
pub const CLOCK_THREAD_CPUTIME_ID: c_int = 3;
#[cfg(target_os = "linux")]
pub const CLOCK_MONOTONIC_RAW: c_int = 4;
#[cfg(target_os = "linux")]
pub const CLOCK_REALTIME_COARSE: c_int = 5;
#[cfg(target_os = "linux")]
pub const CLOCK_MONOTONIC_COARSE: c_int = 6;
#[cfg(target_os = "linux")]
pub const CLOCK_BOOTTIME: c_int = 7;
#[cfg(target_os = "linux")]
pub const CLOCK_REALTIME_ALARM: c_int = 8;
#[cfg(target_os = "linux")]
pub const CLOCK_BOOTTIME_ALARM: c_int = 9;
#[cfg(target_os = "linux")]
pub const CLOCK_TAI: c_int = 11;

#[cfg(target_os = "redox")]
pub const CLOCK_REALTIME: c_int = 1;
#[cfg(target_os = "redox")]
pub const CLOCK_MONOTONIC: c_int = 4;

/// cbindgen:ignore
pub(crate) const UTC: *const c_char = c"UTC".as_ptr().cast();

/// cbindgen:ignore
pub(crate) const DAY_NAMES: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
/// cbindgen:ignore
pub(crate) const MON_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

pub const CLOCK_PROCESS_CPUTIME_ID: clockid_t = 2;
// Can't be time_t because cbindgen UGH
pub const CLOCKS_PER_SEC: c_long = 1_000_000;

pub const TIMER_ABSTIME: c_int = 1;

// Constants for timespec_get and timespec_getres which are C23 analogues to
// clock_gettime/getres.
// The values are offset by one for simplicity since zero represents an error.

/// `TIME_UTC` returns the time since the Unix epoch.
pub const TIME_UTC: c_int = CLOCK_REALTIME + 1;
/// `TIME_MONOTONIC` returns the time from the monotonically increasing clock.
pub const TIME_MONOTONIC: c_int = CLOCK_MONOTONIC + 1;
