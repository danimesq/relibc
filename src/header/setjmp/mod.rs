//! `setjmp.h` implementation.
//!
//! See <https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/setjmp.h.html>.

#[cfg(any(target_arch = "aarch64", target_arch = "arm", target_arch = "x86", target_arch = "x86_64", target_arch = "riscv64"))]
use core::arch::global_asm;

use crate::platform::types::{c_int, c_ulonglong};

macro_rules! platform_specific {
    ($($rust_arch:expr,$c_arch:expr,$ext:expr;)+) => {
        $(
            #[cfg(target_arch = $rust_arch)]
            global_asm!(include_str!(concat!("impl/", $c_arch, "/setjmp.", $ext)));
            #[cfg(target_arch = $rust_arch)]
            global_asm!(include_str!(concat!("impl/", $c_arch, "/sigsetjmp.", $ext)));
            #[cfg(target_arch = $rust_arch)]
            global_asm!(include_str!(concat!("impl/", $c_arch, "/longjmp.", $ext)));
        )+
    }
}

platform_specific! {
    "aarch64","aarch64", "s";
    "x86","i386","s";
    "x86_64","x86_64","s";
    "riscv64", "riscv64", "S";
}

// Redox ARMv7 is a VFPv4 hard-float target. AAPCS32 guarantees d8-d15 are
// callee-saved, so save them directly instead of consulting musl's Linux-only
// __hwcap variable (which Redox does not provide).
#[cfg(all(target_arch = "arm", target_os = "redox", not(target_feature = "vfp4")))]
compile_error!("Redox AArch32 setjmp requires the VFPv4 hard-float target");

#[cfg(all(target_arch = "arm", target_os = "redox", target_feature = "vfp4"))]
global_asm!(include_str!("impl/arm/redox_hardfloat_setjmp.s"));
#[cfg(all(target_arch = "arm", target_os = "redox", target_feature = "vfp4"))]
global_asm!(include_str!("impl/arm/redox_hardfloat_longjmp.s"));
#[cfg(all(target_arch = "arm", target_os = "redox", target_feature = "vfp4"))]
global_asm!(include_str!("impl/arm/redox_hardfloat_sigsetjmp.s"));

// Keep the existing HWCAP-based implementation for other ARM environments.
#[cfg(all(target_arch = "arm", not(target_os = "redox")))]
global_asm!(include_str!("impl/arm/setjmp.s"));
#[cfg(all(target_arch = "arm", not(target_os = "redox")))]
global_asm!(include_str!("impl/arm/longjmp.s"));

//Each platform has different sizes for sigjmp_buf, currently only x86_64 is supported
unsafe extern "C" {
    /// See <https://pubs.opengroup.org/onlinepubs/9799919799/functions/setjmp.html>.
    pub unsafe fn setjmp(env: *mut c_ulonglong) -> c_int;
    /// See <https://pubs.opengroup.org/onlinepubs/9799919799/functions/sigsetjmp.html>.
    pub unsafe fn sigsetjmp(env: *mut c_ulonglong, savemask: c_int) -> c_int;
    /// See <https://pubs.opengroup.org/onlinepubs/9799919799/functions/longjmp.html>.
    pub unsafe fn longjmp(env: *mut c_ulonglong, val: c_int);
}

/// See <https://pubs.opengroup.org/onlinepubs/9799919799/functions/siglongjmp.html>.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn siglongjmp(env: *mut c_ulonglong, val: c_int) {
    unsafe { longjmp(env, val) };
}
