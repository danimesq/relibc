//! AArch32 runtime backend for Redox.
//!
//! This first production slice provides process entry, context switching
//! shims, TLS activation/deactivation and the exec/fork register ABI.
//! Signal delivery is intentionally not registered until its AArch32
//! save/restore trampoline has a complete implementation and QEMU coverage.

use core::{cell::SyncUnsafeCell, ptr::NonNull};

use syscall::error::*;

use crate::{
    Tcb,
    proc::{FdGuard, FdGuardUpper, ForkArgs, fork_inner},
    signal::{PosixStackt, SigStack, get_sigaltstack},
};
use redox_protocols::protocol::{ProcCall, RtSigInfo};

use super::ForkScratchpad;

/// Keep the initial userspace stack below the AArch32 Redox kernel window.
pub const STACK_TOP: usize = 1 << 31;
pub const STACK_SIZE: usize = 1024 * 1024;

/// Per-thread state consumed by the AArch32 signal ABI.
#[derive(Debug, Default)]
#[repr(C)]
pub struct SigArea {
    pub altstack_top: usize,
    pub altstack_bottom: usize,
    pub tmp_r1_r2: [usize; 2],
    pub tmp_r3_r12: [usize; 2],
    pub tmp_sp: usize,
    pub onstack: u64,
    pub disable_signals_depth: u64,
    pub pctl: usize,
    pub last_sig_was_restart: bool,
    pub last_sigstack: Option<NonNull<SigStack>>,
    pub tmp_rt_inf: RtSigInfo,
    pub tmp_id_inf: u64,
}

/// AArch32 integer register snapshot used by the generic signal code.
#[derive(Debug, Default)]
#[repr(C)]
pub struct ArchIntRegs {
    pub r0: usize,
    pub r1: usize,
    pub r2: usize,
    pub r3: usize,
    pub r4: usize,
    pub r5: usize,
    pub r6: usize,
    pub r7: usize,
    pub r8: usize,
    pub r9: usize,
    pub r10: usize,
    pub r11: usize,
    pub r12: usize,
    pub sp: usize,
    pub lr: usize,
    pub pc: usize,
    pub cpsr: usize,
}

/// Clear the userspace thread pointer before replacing the image with exec.
pub unsafe fn deactivate_tcb(open_via_dup: &FdGuardUpper) -> Result<()> {
    let mut env = syscall::EnvRegisters::default();
    let file = open_via_dup.dup_into_upper(b"regs/env")?;
    env.tp = 0;
    file.write(&env)?;
    crate::TLS_ACTIVATED.store(false, core::sync::atomic::Ordering::Relaxed);
    Ok(())
}

unsafe extern "C" fn fork_impl(args: &ForkArgs, initial_rsp: *mut usize) -> usize {
    Error::mux(fork_inner(initial_rsp, args))
}

unsafe extern "C" fn child_hook(scratchpad: *const ForkScratchpad) {
    let scratchpad = unsafe { &*scratchpad };
    let _ = crate::sys::close(scratchpad.cur_filetable_fd);
    unsafe {
        crate::child_hook_common(crate::ChildHookCommonArgs {
            new_thr_fd: FdGuard::new(scratchpad.new_thr_fd),
            new_proc_fd: if scratchpad.new_proc_fd == usize::MAX {
                None
            } else {
                Some(FdGuard::new(scratchpad.new_proc_fd))
            },
            new_filetable_fd: FdGuard::new(scratchpad.new_filetable_fd)
                .to_upper()
                .unwrap(),
        })
    };
}

// fork_inner reserves 20 bytes at initial_rsp: the first 16 bytes contain
// ForkScratchpad and the final four bytes preserve AAPCS32 stack alignment.
core::arch::global_asm!(
    r#"
    .syntax unified
    .arm

    .section .text.__relibc_internal_fork_wrapper, "ax", %progbits
    .balign 4
    .globl __relibc_internal_fork_wrapper
    .type __relibc_internal_fork_wrapper, %function
__relibc_internal_fork_wrapper:
    push {{r4-r11, lr}}
    sub sp, sp, #20
    mov r1, sp
    bl {fork_impl}
    add sp, sp, #20
    pop {{r4-r11, lr}}
    bx lr
    .size __relibc_internal_fork_wrapper, . - __relibc_internal_fork_wrapper

    .section .text.__relibc_internal_fork_ret, "ax", %progbits
    .balign 4
    .globl __relibc_internal_fork_ret
    .type __relibc_internal_fork_ret, %function
__relibc_internal_fork_ret:
    mov r0, sp
    bl {child_hook}
    mov r0, #0
    add sp, sp, #20
    pop {{r4-r11, lr}}
    bx lr
    .size __relibc_internal_fork_ret, . - __relibc_internal_fork_ret

    .section .text.__relibc_internal_rlct_clone_ret, "ax", %progbits
    .balign 4
    .globl __relibc_internal_rlct_clone_ret
    .type __relibc_internal_rlct_clone_ret, %function
__relibc_internal_rlct_clone_ret:
    ldr r4, [sp], #4
    ldr r0, [sp], #4
    ldr r1, [sp], #4
    ldr r2, [sp], #4
    ldr r3, [sp], #4
    blx r4
    bx lr
    .size __relibc_internal_rlct_clone_ret, . - __relibc_internal_rlct_clone_ret

    .section .text.__relibc_internal_sigentry, "ax", %progbits
    .balign 4
    .globl __relibc_internal_sigentry
    .type __relibc_internal_sigentry, %function
__relibc_internal_sigentry:
    // Not registered until the AArch32 signal save/restore trampoline exists.
    bx lr
    .size __relibc_internal_sigentry, . - __relibc_internal_sigentry
    "#,
    fork_impl = sym fork_impl,
    child_hook = sym child_hook,
);

unsafe extern "C" {
    pub fn __relibc_internal_fork_wrapper(args: usize) -> usize;
    pub fn __relibc_internal_fork_ret();
    pub fn __relibc_internal_rlct_clone_ret();
    pub fn __relibc_internal_sigentry();
}

/// Current AArch32 stack pointer.
pub fn current_sp() -> usize {
    let sp: usize;
    unsafe {
        core::arch::asm!(
            "mov {value}, sp",
            value = out(reg) sp,
            options(nomem, nostack, preserves_flags)
        );
    }
    sp
}

/// Enter the signal trampoline after the caller has restored the signal mask.
///
/// Save the return PC in Sigcontrol before branching into the same entry path
/// used by an asynchronously delivered signal.
pub unsafe fn manually_enter_trampoline() {
    let control = unsafe { &Tcb::current().unwrap().os_specific.control };
    control.saved_archdep_reg.set(0);
    let saved_ip = &raw const control.saved_ip as usize;

    unsafe {
        core::arch::asm!(
            "bl 2f",
            "b 3f",
            "2:",
            "str lr, [r0]",
            "b __relibc_internal_sigentry",
            "3:",
            in("r0") saved_ip,
            lateout("lr") _,
        );
    }
}

/// Return the active POSIX alternate-stack state.
pub unsafe fn arch_pre(stack: &mut SigStack, os: &mut SigArea) -> PosixStackt {
    get_sigaltstack(os, stack.regs.sp).into()
}

/// Map an architecture exception to its POSIX signal and code.
pub(crate) fn map_err_code(excp: &syscall::Exception) -> (usize, usize) {
    use redox_protocols::protocol::*;
    // The current ARMv7 kernel exception ABI reports a data abort as code 1
    // and a prefetch abort as code 2. It does not yet expose the detailed FSR
    // syndrome to userspace, so classify both conservatively as SIGSEGV.
    match excp.code {
        1 | 2 => (SIGSEGV, 1),
        _ => (SIGABRT, 0),
    }
}

/// Redirect a saved user register frame through the generic signal entry.
pub fn arch_ret_to_sig(stack: &mut SigStack, control: &syscall::Sigcontrol) {
    let old_pc = core::mem::replace(
        &mut stack.regs.pc,
        __relibc_internal_sigentry as *const () as usize,
    );
    control.saved_ip.set(old_pc);
    // The kernel's AArch32 sig_archdep_reg contract preserves r0, not CPSR.
    control.saved_archdep_reg.set(stack.regs.r0);
}

pub(crate) static PROC_FD: SyncUnsafeCell<usize> = SyncUnsafeCell::new(usize::MAX);
static PROC_CALL: [usize; 1] = [ProcCall::Sigdeq as usize];
