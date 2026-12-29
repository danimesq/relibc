//! AArch32 user-register structures exposed through <sys/user.h>.
//!
//! The register and floating-point layouts follow the 32-bit ARM userspace
//! ABI. The legacy FPA register payload is represented as three raw 32-bit
//! words per register because Rust has no C-compatible bitfield type. The
//! storage layout is identical; users that need individual FPA bitfields
//! should decode those words explicitly.

use crate::platform::types::{c_char, c_int, c_long, c_uint, c_ulong, c_ulonglong, c_void};

/// General-purpose registers saved in an AArch32 user register frame.
///
/// The 18 words contain r0-r15, the original r0 value, and CPSR in the
/// established ARM user-register order.
#[repr(C)]
pub struct user_regs_struct {
    pub uregs: [c_ulong; 18],
}

/// One legacy ARM FPA register, stored as its three ABI words.
#[repr(C)]
pub struct fp_reg {
    pub words: [c_uint; 3],
}

/// Legacy ARM floating-point register state used by ptrace and core files.
#[repr(C)]
pub struct user_fp {
    pub fpregs: [fp_reg; 8],
    pub fpsr: c_uint,
    pub fpcr: c_uint,
    pub ftype: [u8; 8],
    pub init_flag: c_uint,
}

/// VFP/NEON register state for AArch32.
#[repr(C)]
pub struct user_vfp {
    pub fpregs: [c_ulonglong; 32],
    pub fpscr: c_ulong,
}

/// VFP exception state exposed by the AArch32 signal ABI.
#[repr(C)]
pub struct user_vfp_exc {
    pub fpexc: c_ulong,
    pub fpinst: c_ulong,
    pub fpinst2: c_ulong,
}

/// Legacy process snapshot exposed by <sys/user.h>.
#[repr(C)]
pub struct user {
    pub regs: user_regs_struct,
    pub u_fpvalid: c_int,
    pub u_tsize: c_ulong,
    pub u_dsize: c_ulong,
    pub u_ssize: c_ulong,
    pub start_code: c_ulong,
    pub start_stack: c_ulong,
    pub signal: c_long,
    pub reserved: c_int,
    pub u_ar0: c_ulong,
    pub magic: c_ulong,
    pub u_comm: [c_char; 32],
    pub u_debugreg: [c_int; 8],
    pub u_fp: user_fp,
    pub u_fp0: *mut c_void,
}

pub type elf_greg_t = c_ulong;
pub type elf_gregset_t = [c_ulong; 18];
pub type elf_fpregset_t = user_fp;

// Keep the fundamental AArch32 layouts honest at compile time.
#[cfg(target_arch = "arm")]
const _: () = {
    assert!(core::mem::size_of::<user_regs_struct>() == 18 * 4);
    assert!(core::mem::size_of::<fp_reg>() == 3 * 4);
    assert!(core::mem::size_of::<user_fp>() == 116);
    assert!(core::mem::size_of::<user_vfp>() == 264);
    assert!(core::mem::align_of::<user_vfp>() == 8);
    assert!(core::mem::size_of::<user_vfp_exc>() == 12);
    assert!(core::mem::size_of::<user>() == 296);
    assert!(core::mem::offset_of!(user, u_fp) == 176);
    assert!(core::mem::offset_of!(user, u_fp0) == 292);
};
