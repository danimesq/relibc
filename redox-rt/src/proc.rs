use core::{cell::SyncUnsafeCell, cmp, fmt::Debug, ops::Range};
#[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
use core::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

use crate::{
    DYNAMIC_PROC_INFO, RtTcb, StaticProcInfo,
    arch::*,
    auxv_defs::*,
    read_proc_meta,
    sys::{fstat, open, sys_call, sys_call_wo},
};
use redox_protocols::protocol::{O_CLOEXEC, ProcCall, ThreadCall};

use alloc::{boxed::Box, vec, vec::Vec};

use goblin::elf::header::ET_DYN;
//TODO: allow use of either 32-bit or 64-bit programs
#[cfg(target_pointer_width = "32")]
use goblin::elf32::{
    header::Header,
    program_header::program_header32::{PF_R, PF_W, PF_X, PT_INTERP, PT_LOAD, ProgramHeader},
};
#[cfg(target_pointer_width = "64")]
use goblin::elf64::{
    header::Header,
    program_header::program_header64::{PF_R, PF_W, PF_X, PT_INTERP, PT_LOAD, ProgramHeader},
};

use syscall::{
    CallFlags, EXEC_STACK_HAS_CWD, EXEC_STACK_MAGIC, EXEC_STACK_VERSION, ExecStackAuxv,
    ExecStackHeader, GrantDesc, GrantFlags, MAP_FIXED_NOREPLACE, MAP_SHARED, Map, PAGE_SIZE,
    PROT_EXEC, PROT_READ, PROT_WRITE, SetSighandlerData,
    error::*,
    flag::{MapFlags, SEEK_SET},
};

pub enum FexecResult {
    Interp {
        path: Box<[u8]>,
        interp_override: InterpOverride,
    },
}
pub struct InterpOverride {
    phdrs_vaddr: usize,
    at_entry: usize,
    at_phnum: usize,
    at_phent: usize,
    name: Box<[u8]>,
    min_mmap_addr: usize,
    grants_fd: usize,
}
/// Append a plain C-ABI structure to the kernel startup request.
fn append_exec_stack_pod<T>(payload: &mut Vec<u8>, value: &T) {
    // SAFETY: The caller only passes repr(C) startup ABI structures containing
    // integer fields, with no references or uninitialized padding.
    let bytes =
        unsafe { core::slice::from_raw_parts((value as *const T).cast::<u8>(), size_of::<T>()) };
    payload.extend_from_slice(bytes);
}

/// Encode argv/envp as counted, NUL-terminated byte strings.
fn append_exec_stack_strings(payload: &mut Vec<u8>, strings: &[&[u8]]) -> Result<()> {
    for value in strings {
        if value.contains(&0) {
            return Err(Error::new(EINVAL));
        }
        let size = value.len().checked_add(1).ok_or(Error::new(E2BIG))?;
        payload.try_reserve(size).map_err(|_| Error::new(ENOMEM))?;
        payload.extend_from_slice(value);
        payload.push(0);
    }
    Ok(())
}

/// Test-only state for the ARMv7 exec-stack rollback race harness.
///
/// This records the exact destination descriptor created by the in-flight
/// `fexec_impl`, rather than opening a second unrelated empty address space.
/// The sibling pthread uses the feature-gated `test-retain` selector to create
/// a second handle backed by the same address-space Arc after the exec writer returns.
#[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
static EXEC_DESTINATION_ADDRSPACE_FD: AtomicUsize = AtomicUsize::new(usize::MAX);
#[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
static EXEC_RETAINED_ADDRSPACE_FD: AtomicUsize = AtomicUsize::new(usize::MAX);

#[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
fn exec_probe_open(path: &[u8]) -> i32 {
    match RtTcb::current().thread_fd().dup_into_upper(path) {
        Ok(fd) => {
            drop(fd);
            0
        }
        Err(error) => error.errno as i32,
    }
}

/// Read the kernel's post-rollback grant/frame/Arc snapshot into a C buffer.
///
/// Layout: magic, free_before, used_before, free_after, used_after,
/// addrspace_refs, grant_present, grant_base, phys_contiguous_grant,
/// origin_frame_matches, overlapping_grants, current_frame.
#[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redox_rt_test_read_exec_rollback_stats(
    out: *mut usize,
    count: usize,
) -> i32 {
    const STATS_LEN: usize = 12;
    if out.is_null() || count < STATS_LEN {
        return EINVAL;
    }

    let fd = match RtTcb::current()
        .thread_fd()
        .dup_into_upper(b"test-read-exec-rollback-stats")
    {
        Ok(fd) => fd,
        Err(error) => return error.errno as i32,
    };

    let mut values = [0usize; STATS_LEN];
    let bytes = unsafe {
        core::slice::from_raw_parts_mut(
            values.as_mut_ptr().cast::<u8>(),
            STATS_LEN * core::mem::size_of::<usize>(),
        )
    };
    let read = match fd.read(bytes) {
        Ok(read) => read,
        Err(error) => return error.errno as i32,
    };
    if read != bytes.len() {
        return EIO;
    }

    unsafe {
        core::ptr::copy_nonoverlapping(values.as_ptr(), out, STATS_LEN);
    }
    0
}

#[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
fn exec_probe_retained_fd() -> Result<usize> {
    let fd = EXEC_RETAINED_ADDRSPACE_FD.load(AtomicOrdering::Acquire);
    if fd == usize::MAX {
        Err(Error::new(EBADF))
    } else {
        Ok(fd)
    }
}

/// Arm the kernel rendezvous from the calling pthread's own thread capability.
#[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
#[unsafe(no_mangle)]
pub extern "C" fn redox_rt_test_arm_exec_publish_pause() -> i32 {
    exec_probe_open(b"test-arm-exec-publish-pause")
}

/// Arm the independent final-publication failure.
#[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
#[unsafe(no_mangle)]
pub extern "C" fn redox_rt_test_fail_next_exec_publish() -> i32 {
    exec_probe_open(b"test-fail-exec-publish")
}

/// Arm the independent partial stack-frame allocation failpoint.
#[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
#[unsafe(no_mangle)]
pub extern "C" fn redox_rt_test_fail_next_exec_stack_frame_after_one() -> i32 {
    exec_probe_open(b"test-fail-exec-stack-frame-after-one")
}

/// Wait at the kernel rendezvous using the calling pthread's thread capability.
#[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
#[unsafe(no_mangle)]
pub extern "C" fn redox_rt_test_wait_exec_publish_pause() -> i32 {
    exec_probe_open(b"test-wait-exec-publish-pause")
}

/// Release the paused exec writer from the calling pthread.
#[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
#[unsafe(no_mangle)]
pub extern "C" fn redox_rt_test_release_exec_publish_pause() -> i32 {
    exec_probe_open(b"test-release-exec-publish-pause")
}

/// Retain the exact in-flight destination handle across the writer's error return.
///
/// The feature-gated `test-retain` dup operation creates a new Proc handle
/// retaining the exact same AddrSpaceWrapper Arc. Ordinary `empty` dup creates
/// a distinct address space and must not be used for this race harness.
#[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
#[unsafe(no_mangle)]
pub extern "C" fn redox_rt_test_retain_exec_destination_addrspace() -> i32 {
    let fd = EXEC_DESTINATION_ADDRSPACE_FD.load(AtomicOrdering::Acquire);
    if fd == usize::MAX {
        return EBADF as i32;
    }

    match crate::sys::dup_into_upper(fd, b"test-retain") {
        Ok(retained_fd) => {
            let previous = EXEC_RETAINED_ADDRSPACE_FD.swap(retained_fd, AtomicOrdering::AcqRel);
            if previous != usize::MAX {
                let _ = crate::sys::close(previous);
            }
            0
        }
        Err(error) => error.errno as i32,
    }
}

#[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
fn exec_probe_write_addrspace(words: &[usize]) -> i32 {
    let fd = match exec_probe_retained_fd() {
        Ok(fd) => fd,
        Err(error) => return error.errno as i32,
    };
    let bytes = unsafe {
        core::slice::from_raw_parts(
            words.as_ptr().cast::<u8>(),
            words.len() * core::mem::size_of::<usize>(),
        )
    };
    match syscall::write(fd, bytes) {
        Ok(written) if written == bytes.len() => 0,
        Ok(_) => EIO as i32,
        Err(error) => error.errno as i32,
    }
}

/// Unmap the full 1 MiB stack range through the ordinary AddrSpace write ABI.
#[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
#[unsafe(no_mangle)]
pub extern "C" fn redox_rt_test_unmap_exec_stack_range() -> i32 {
    let words = [
        syscall::flag::ADDRSPACE_OP_MUNMAP,
        STACK_TOP - STACK_SIZE,
        STACK_SIZE,
    ];
    exec_probe_write_addrspace(&words)
}

/// Install a one-page anonymous replacement grant at the original stack base.
#[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
#[unsafe(no_mangle)]
pub extern "C" fn redox_rt_test_map_exec_stack_replacement(source_address: usize) -> i32 {
    let destination_fd = match exec_probe_retained_fd() {
        Ok(fd) => fd,
        Err(error) => return error.errno as i32,
    };
    // The sibling transfers a page it allocated and dirtied in the live source
    // address space before exec. This guarantees the replacement frame cannot
    // alias the original stack frame that was just unmapped.
    let source_fd = match RtTcb::current().thread_fd().dup_into_upper(b"addrspace") {
        Ok(fd) => fd,
        Err(error) => return error.errno as i32,
    };
    let words = [
        syscall::flag::ADDRSPACE_OP_TRANSFER,
        source_fd.as_raw_fd(),
        source_address,
        STACK_TOP - STACK_SIZE,
        PAGE_SIZE,
        (MapFlags::PROT_READ | MapFlags::PROT_WRITE | MapFlags::MAP_FIXED_NOREPLACE).bits(),
    ];
    let bytes = unsafe {
        core::slice::from_raw_parts(
            words.as_ptr().cast::<u8>(),
            words.len() * core::mem::size_of::<usize>(),
        )
    };
    match syscall::write(destination_fd, bytes) {
        Ok(address) if address == STACK_TOP - STACK_SIZE => 0,
        Ok(_) => EIO as i32,
        Err(error) => error.errno as i32,
    }
}

/// Return 1 when a conflicting grant still occupies the replacement page.
///
/// MAP_FIXED_NOREPLACE is the normal AddrSpace mapping path and avoids relying
/// on the current file offset of a positioned scheme descriptor. If the page
/// was removed by rollback, this probe's temporary mapping is immediately
/// removed again before returning 0.
#[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
#[unsafe(no_mangle)]
pub extern "C" fn redox_rt_test_exec_stack_replacement_present() -> i32 {
    let fd = match exec_probe_retained_fd() {
        Ok(fd) => fd,
        Err(error) => return error.errno as i32,
    };
    let base = STACK_TOP - STACK_SIZE;
    let words = [
        syscall::flag::ADDRSPACE_OP_MMAP,
        usize::MAX,
        0,
        base,
        PAGE_SIZE,
        (MapFlags::PROT_READ | MapFlags::PROT_WRITE | MapFlags::MAP_FIXED_NOREPLACE).bits(),
    ];
    let bytes = unsafe {
        core::slice::from_raw_parts(
            words.as_ptr().cast::<u8>(),
            words.len() * core::mem::size_of::<usize>(),
        )
    };

    match syscall::write(fd, bytes) {
        Err(error) if error.errno == EEXIST => 1,
        Ok(address) if address == base => {
            let unmap = [
                syscall::flag::ADDRSPACE_OP_MUNMAP,
                base,
                PAGE_SIZE,
            ];
            let unmap_bytes = unsafe {
                core::slice::from_raw_parts(
                    unmap.as_ptr().cast::<u8>(),
                    unmap.len() * core::mem::size_of::<usize>(),
                )
            };
            match syscall::write(fd, unmap_bytes) {
                Ok(written)
                    if written
                        == unmap.len() * core::mem::size_of::<usize>() =>
                {
                    0
                }
                Ok(_) => EIO as i32,
                Err(error) => error.errno as i32,
            }
        }
        Ok(_) => EIO as i32,
        Err(error) => error.errno as i32,
    }
}

/// Remove the replacement grant after its ownership assertion.
#[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
#[unsafe(no_mangle)]
pub extern "C" fn redox_rt_test_unmap_exec_stack_replacement() -> i32 {
    let words = [
        syscall::flag::ADDRSPACE_OP_MUNMAP,
        STACK_TOP - STACK_SIZE,
        PAGE_SIZE,
    ];
    exec_probe_write_addrspace(&words)
}

/// Close the retained descriptor after all assertions have completed.
#[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
#[unsafe(no_mangle)]
pub extern "C" fn redox_rt_test_close_exec_destination_addrspace() -> i32 {
    let fd = EXEC_RETAINED_ADDRSPACE_FD.swap(usize::MAX, AtomicOrdering::AcqRel);
    if fd == usize::MAX {
        return EBADF as i32;
    }
    match crate::sys::close(fd) {
        Ok(_) => 0,
        Err(error) => error.errno as i32,
    }
}

pub struct ExtraInfo<'a> {
    pub cwd: Option<&'a [u8]>,
    // POSIX states that while sigactions are reset, ignored sigactions will remain ignored.
    pub sigignmask: u64,
    // POSIX also states that the sigprocmask must be preserved across execs.
    pub sigprocmask: u64,
    /// File mode creation mask (POSIX)
    pub umask: u32,
    /// Thread handle
    pub thr_fd: usize,
    /// Process handle
    pub proc_fd: usize,
    /// Namespace handle
    pub ns_fd: Option<usize>,
    /// CWD handle
    pub cwd_fd: Option<usize>,
    /// Filetable handle
    pub filetable_fd: Option<usize>,
    /// If the process for which the image is to be loaded the same as the currently running process
    pub same_process: bool,
}

#[expect(clippy::too_many_arguments)]
pub fn fexec_impl(
    image_file: FdGuardUpper,
    thread_fd: &FdGuardUpper,
    proc_fd: &FdGuardUpper,
    path: &[u8],
    args: &[&[u8]],
    envs: &[&[u8]],
    extrainfo: &ExtraInfo,
    interp_override: Option<InterpOverride>,
) -> Result<Option<FexecResult>> {
    // Here, we do the minimum part of loading an application, which is what the kernel used to do.
    // We load the executable into memory (albeit at different offsets in this executable), fix
    // some misalignments, and then switch address space.

    let mut header_bytes = [0_u8; size_of::<Header>()];
    pread_all(&image_file, 0, &mut header_bytes)?;
    let header = Header::from_bytes(&header_bytes);

    if header.e_ident[..4] != [0x7F, 0x45, 0x4C, 0x46] {
        // Not an ELF, according to posix_spawn() just throw error here
        return Err(Error::new(ENOEXEC));
    }

    let grants_fd = if let Some(interp) = interp_override.as_ref() {
        FdGuard::new(interp.grants_fd).to_upper()?
    } else {
        let current_addrspace_fd = thread_fd.dup_into_upper(b"addrspace")?;
        current_addrspace_fd.dup_into_upper(b"empty")?
    };

    // Publish this exact in-flight destination descriptor to the sibling test
    // pthread. It remains valid until the paused exec write has returned.
    #[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
    EXEC_DESTINATION_ADDRSPACE_FD.store(grants_fd.as_raw_fd(), AtomicOrdering::Release);
    grants_fd.fcntl(redox_protocols::protocol::F_SETFD, O_CLOEXEC)?;

    // Never allow more than 1 MiB of program headers.
    const MAX_PH_SIZE: usize = 1024 * 1024;
    let phentsize = u64::from(header.e_phentsize) as usize;
    let phnum = u64::from(header.e_phnum) as usize;
    let pheaders_size = phentsize
        .saturating_mul(phnum)
        .saturating_add(size_of::<Header>());

    if pheaders_size > MAX_PH_SIZE {
        return Err(Error::new(E2BIG));
    }
    let mut phs_raw = vec![0_u8; pheaders_size];
    phs_raw[..size_of::<Header>()].copy_from_slice(&header_bytes);
    let phs = &mut phs_raw[size_of::<Header>()..];

    // TODO: Remove clone, but this would require more as_refs and as_muts
    let mut min_mmap_addr = interp_override
        .as_ref()
        .map(|interp| interp.min_mmap_addr)
        .unwrap_or(PAGE_SIZE);
    let mut update_min_mmap_addr = |addr: usize, size: usize| {
        min_mmap_addr = cmp::max(min_mmap_addr, (addr + size).next_multiple_of(PAGE_SIZE));
    };

    #[cfg(target_pointer_width = "64")]
    let header_e_phoff = header.e_phoff;
    #[cfg(target_pointer_width = "32")]
    let header_e_phoff = u64::from(header.e_phoff);
    pread_all(&image_file, header_e_phoff, phs).map_err(|_| Error::new(EIO))?;

    let mut span: Option<Range<usize>> = None;
    for ph_idx in 0..phnum {
        let ph_bytes = &phs[ph_idx * phentsize..(ph_idx + 1) * phentsize];
        let segment: &ProgramHeader =
            plain::from_bytes(ph_bytes).map_err(|_| Error::new(EINVAL))?;
        if segment.p_type != PT_LOAD {
            continue;
        }

        let voff = segment.p_vaddr as usize % PAGE_SIZE;
        let vaddr = segment.p_vaddr as usize - voff;
        let vsize = (segment.p_memsz as usize + voff).next_multiple_of(segment.p_align as usize);
        let b = vaddr..vaddr + vsize;

        span = Some(if let Some(a) = span {
            a.start.min(b.start)..a.end.max(b.end)
        } else {
            b
        });
    }
    let span = span.expect("ELF executables must contain at least one `PT_LOAD` segment");
    let span_size = (span.end - span.start).next_multiple_of(PAGE_SIZE);

    let base_addr = if header.e_type == ET_DYN {
        // PIE
        let addr = mmap_anon_remote(&grants_fd, 0, 0, span_size, MapFlags::PROT_NONE)?;
        update_min_mmap_addr(addr, span_size);
        addr
    } else {
        mmap_anon_remote(
            &grants_fd,
            0,
            span.start,
            span_size,
            MapFlags::MAP_FIXED_NOREPLACE,
        )?;
        update_min_mmap_addr(span.start, span_size);
        0
    };

    let mut phdrs_vaddr = 0;
    let mut interpreter = None;

    for ph_idx in 0..phnum {
        let ph_bytes = &phs[ph_idx * phentsize..(ph_idx + 1) * phentsize];
        let segment: &ProgramHeader =
            plain::from_bytes(ph_bytes).map_err(|_| Error::new(EINVAL))?;
        let mut flags = if segment.p_flags & PF_R == PF_R {
            syscall::PROT_READ
        } else {
            syscall::PROT_NONE
        };

        // W ^ X. If it is executable, do not allow it to be writable, even if requested
        if segment.p_flags & PF_X == PF_X {
            flags |= syscall::PROT_EXEC;
        } else if segment.p_flags & PF_W == PF_W {
            flags |= syscall::PROT_WRITE;
        }

        match segment.p_type {
            // PT_INTERP must come before any PT_LOAD, so we don't have to iterate twice.
            PT_INTERP => {
                let mut interp = vec![0_u8; segment.p_filesz as usize];
                #[cfg(target_pointer_width = "64")]
                let segment_p_offset = segment.p_offset;
                #[cfg(target_pointer_width = "32")]
                let segment_p_offset = u64::from(segment.p_offset);
                pread_all(&image_file, segment_p_offset, &mut interp)?;

                interpreter = Some(interp.into_boxed_slice());
            }
            PT_LOAD => {
                let voff = segment.p_vaddr as usize % PAGE_SIZE;
                let vaddr = segment.p_vaddr as usize - voff;
                let filesz = segment.p_filesz as usize;

                let total_page_count = (segment.p_memsz as usize + voff).div_ceil(PAGE_SIZE);

                // The case where segments overlap so that they share one page, is not handled.
                // TODO: Should it be?

                if segment.p_filesz > segment.p_memsz {
                    return Err(Error::new(ENOEXEC));
                }

                mmap_anon_remote(
                    &grants_fd,
                    0,
                    base_addr + vaddr,
                    total_page_count * PAGE_SIZE,
                    flags | MapFlags::MAP_FIXED,
                )?;

                if segment.p_offset <= header.e_phoff
                    && header.e_phoff < segment.p_offset + segment.p_filesz
                {
                    phdrs_vaddr =
                        (header.e_phoff - segment.p_offset + segment.p_vaddr) as usize + base_addr;
                }

                // TODO: Attempt to mmap with MAP_PRIVATE directly from the image file instead.

                if filesz > 0 {
                    let (_guard, dst_memory) = unsafe {
                        MmapGuard::map_mut_anywhere(
                            &grants_fd,
                            base_addr + vaddr,                           // offset
                            (voff + filesz).next_multiple_of(PAGE_SIZE), // size
                        )?
                    };
                    #[cfg(target_pointer_width = "64")]
                    let segment_p_offset = segment.p_offset;
                    #[cfg(target_pointer_width = "32")]
                    let segment_p_offset = u64::from(segment.p_offset);
                    pread_all(
                        &image_file,
                        segment_p_offset,
                        &mut dst_memory[voff..voff + filesz],
                    )?;
                }
            }
            _ => continue,
        }
    }

    if let Some(interpreter_path) = interpreter {
        return Ok(Some(FexecResult::Interp {
            path: interpreter_path,
            interp_override: InterpOverride {
                at_entry: base_addr + header.e_entry as usize,
                at_phnum: phnum,
                at_phent: phentsize,
                phdrs_vaddr,
                name: path.into(),
                min_mmap_addr,
                grants_fd: grants_fd.take(),
            },
        }));
    }

    // Build a pointer-free request. The kernel validates and copies all of
    // this input before switching away from the current address space.
    let mut argv_blob = Vec::new();
    append_exec_stack_strings(&mut argv_blob, args)?;

    let mut env_blob = Vec::new();
    append_exec_stack_strings(&mut env_blob, envs)?;

    let cwd = extrainfo.cwd.unwrap_or(&[]);
    if cwd.contains(&0) {
        return Err(Error::new(EINVAL));
    }

    let mut auxv = Vec::new();
    auxv.try_reserve_exact(20).map_err(|_| Error::new(ENOMEM))?;
    auxv.push(ExecStackAuxv {
        key: AT_PAGESZ,
        value: PAGE_SIZE,
    });
    if let Some(ref r#override) = interp_override {
        auxv.push(ExecStackAuxv {
            key: AT_ENTRY,
            value: r#override.at_entry,
        });
        auxv.push(ExecStackAuxv {
            key: AT_BASE,
            value: base_addr,
        });
        auxv.push(ExecStackAuxv {
            key: AT_PHDR,
            value: r#override.phdrs_vaddr,
        });
    } else {
        auxv.push(ExecStackAuxv {
            key: AT_ENTRY,
            value: base_addr + header.e_entry as usize,
        });
        auxv.push(ExecStackAuxv {
            key: AT_PHDR,
            value: phdrs_vaddr,
        });
    }
    auxv.push(ExecStackAuxv {
        key: AT_PHNUM,
        value: interp_override
            .as_ref()
            .map_or(header.e_phnum as usize, |o| o.at_phnum),
    });
    auxv.push(ExecStackAuxv {
        key: AT_PHENT,
        value: interp_override
            .as_ref()
            .map_or(header.e_phentsize as usize, |o| o.at_phent),
    });

    if extrainfo.cwd.is_some() {
        // The kernel replaces the pointer placeholder with the final address
        // of the copied cwd string in the new stack.
        auxv.push(ExecStackAuxv {
            key: AT_REDOX_INITIAL_CWD_PTR,
            value: 0,
        });
        auxv.push(ExecStackAuxv {
            key: AT_REDOX_INITIAL_CWD_LEN,
            value: cwd.len(),
        });
    }

    #[cfg(target_pointer_width = "32")]
    {
        auxv.push(ExecStackAuxv {
            key: AT_REDOX_INHERITED_SIGIGNMASK_HI,
            value: (extrainfo.sigignmask >> 32) as usize,
        });
    }
    auxv.push(ExecStackAuxv {
        key: AT_REDOX_INHERITED_SIGIGNMASK,
        value: extrainfo.sigignmask as usize,
    });
    #[cfg(target_pointer_width = "32")]
    {
        auxv.push(ExecStackAuxv {
            key: AT_REDOX_INHERITED_SIGPROCMASK_HI,
            value: (extrainfo.sigprocmask >> 32) as usize,
        });
    }
    auxv.push(ExecStackAuxv {
        key: AT_REDOX_INHERITED_SIGPROCMASK,
        value: extrainfo.sigprocmask as usize,
    });
    auxv.push(ExecStackAuxv {
        key: AT_REDOX_UMASK,
        value: extrainfo.umask as usize,
    });
    auxv.push(ExecStackAuxv {
        key: AT_REDOX_THR_FD,
        value: extrainfo.thr_fd,
    });
    auxv.push(ExecStackAuxv {
        key: AT_REDOX_PROC_FD,
        value: extrainfo.proc_fd,
    });
    auxv.push(ExecStackAuxv {
        key: AT_REDOX_NS_FD,
        value: extrainfo.ns_fd.unwrap_or(usize::MAX),
    });
    auxv.push(ExecStackAuxv {
        key: AT_REDOX_CWD_FD,
        value: extrainfo.cwd_fd.unwrap_or(usize::MAX),
    });
    auxv.push(ExecStackAuxv {
        key: AT_REDOX_FILETABLE_FD,
        value: extrainfo.filetable_fd.unwrap_or(usize::MAX),
    });

    let header = ExecStackHeader {
        magic: EXEC_STACK_MAGIC,
        version: EXEC_STACK_VERSION,
        flags: if extrainfo.cwd.is_some() {
            EXEC_STACK_HAS_CWD
        } else {
            0
        },
        reserved: 0,
        addrspace_fd: grants_fd.as_raw_fd(),
        entry: base_addr + header.e_entry as usize,
        stack_top: STACK_TOP,
        stack_size: STACK_SIZE,
        argc: args.len(),
        argv_size: argv_blob.len(),
        envc: envs.len(),
        env_size: env_blob.len(),
        auxc: auxv.len(),
        cwd_size: if extrainfo.cwd.is_some() {
            cwd.len()
        } else {
            0
        },
    };

    let request_size = size_of::<ExecStackHeader>()
        .checked_add(
            auxv.len()
                .checked_mul(size_of::<ExecStackAuxv>())
                .ok_or(Error::new(E2BIG))?,
        )
        .and_then(|size| size.checked_add(argv_blob.len()))
        .and_then(|size| size.checked_add(env_blob.len()))
        .and_then(|size| {
            size.checked_add(if extrainfo.cwd.is_some() {
                cwd.len()
            } else {
                0
            })
        })
        .ok_or(Error::new(E2BIG))?;
    let mut startup_request = Vec::new();
    startup_request
        .try_reserve_exact(request_size)
        .map_err(|_| Error::new(ENOMEM))?;
    append_exec_stack_pod(&mut startup_request, &header);
    for entry in &auxv {
        append_exec_stack_pod(&mut startup_request, entry);
    }
    startup_request.extend_from_slice(&argv_blob);
    startup_request.extend_from_slice(&env_blob);
    if extrainfo.cwd.is_some() {
        startup_request.extend_from_slice(cwd);
    }

    if let Ok(sighandler_fd) = thread_fd.dup_into_upper(b"sighandler") {
        let _ = sighandler_fd.write(&SetSighandlerData {
            user_handler: 0,
            excp_handler: 0,
            thread_control_addr: 0,
            proc_control_addr: 0,
        });
        // TODO: sync with procmgr
    }

    // TODO: Restore old name if exec failed?
    {
        let mut buf = [0; 32];
        let new_name = interp_override.as_ref().map_or(path, |o| &o.name);
        let len = new_name.len().min(32);
        buf[..len].copy_from_slice(&new_name[..len]);
        let _ = sys_call_wo(
            proc_fd.as_raw_fd(),
            &buf,
            CallFlags::empty(),
            &[ProcCall::Rename as u64],
        );
    }

    // TODO: Error handling
    let _ = sys_call(
        proc_fd.as_raw_fd(),
        CallFlags::empty(),
        &[ProcCall::DisableSetpgid as u64],
    );

    if interp_override.is_some() {
        let mmap_min_fd = grants_fd.dup_into_upper(b"mmap-min-addr")?;
        let _ = mmap_min_fd.write(&usize::to_ne_bytes(min_mmap_addr));
    }

    let addrspace_selection_fd = thread_fd.dup_into_upper(b"current-addrspace-exec")?;
    let exec_write_result = addrspace_selection_fd.write(&startup_request);
    #[cfg(all(target_arch = "arm", feature = "exec-lifecycle-probe"))]
    EXEC_DESTINATION_ADDRSPACE_FD.store(usize::MAX, AtomicOrdering::Release);
    exec_write_result?;

    // Close all O_CLOEXEC file descriptors. TODO: close_range?
    if extrainfo.same_process {
        // NOTE: This approach of implementing O_CLOEXEC will not work in multithreaded
        // scenarios. While execve() is undefined according to POSIX if there exist sibling
        // threads, it could still be allowed by keeping certain file descriptors and instead
        // set the active file table.
        let _siglock = crate::signal::tmp_disable_signals();
        let fds_to_close = {
            let guard = crate::current_filetable().inner.lock();
            let mut fds = alloc::vec::Vec::new();
            for (fd, flags) in guard.iter() {
                if fd == addrspace_selection_fd.as_raw_fd() {
                    continue; // Will be closed below
                }

                if flags & O_CLOEXEC == O_CLOEXEC || fd == image_file.as_raw_fd() {
                    fds.push(fd);
                }
            }

            fds
        };

        let fds_to_close_bytes: &[u8] = unsafe {
            core::slice::from_raw_parts(
                fds_to_close.as_ptr() as *mut u8,
                fds_to_close.len() * core::mem::size_of::<usize>(),
            )
        };

        {
            let filetable_fd = thread_fd.dup_into_upper(b"filetable-binary")?;
            let _ = filetable_fd.call_wo(
                fds_to_close_bytes,
                CallFlags::empty(),
                &[syscall::FileTableVerb::Close as u64],
            );
        }
        {
            let mut guard = crate::current_filetable().inner.lock();
            for fd in fds_to_close {
                let _ = guard.remove(fd);
            }
        }

        unsafe {
            deactivate_tcb(thread_fd)?;
        }

        drop(crate::current_filetable().take());

        // Dropping this FD will cause the address space switch.
        drop(addrspace_selection_fd);
        unreachable!();
    } else {
        Ok(None)
    }
}
fn write_usizes<const N: usize>(fd: &FdGuardUpper, usizes: [usize; N]) -> Result<usize> {
    fd.write(unsafe { plain::as_bytes(&usizes) })
}
pub fn mmap_remote(
    addrspace_fd: &FdGuardUpper,
    fd: &FdGuardUpper,
    offset: usize,
    dst_addr: usize,
    len: usize,
    flags: MapFlags,
) -> Result<usize> {
    write_usizes(
        addrspace_fd,
        [
            // op
            syscall::flag::ADDRSPACE_OP_MMAP,
            // fd
            fd.as_raw_fd(),
            // "offset"
            offset,
            // address
            dst_addr,
            // size
            len,
            // flags
            flags.bits(),
        ],
    )
}
pub fn mmap_anon_remote(
    addrspace_fd: &FdGuardUpper,
    offset: usize,
    dst_addr: usize,
    len: usize,
    flags: MapFlags,
) -> Result<usize> {
    write_usizes(
        addrspace_fd,
        [
            // op
            syscall::flag::ADDRSPACE_OP_MMAP,
            // fd
            !0,
            // "offset"
            offset,
            // address
            dst_addr,
            // size
            len,
            // flags
            flags.bits(),
        ],
    )
}
pub fn mprotect_remote(
    addrspace_fd: &FdGuardUpper,
    addr: usize,
    len: usize,
    flags: MapFlags,
) -> Result<()> {
    write_usizes(
        addrspace_fd,
        [
            // op
            syscall::flag::ADDRSPACE_OP_MPROTECT,
            // address
            addr,
            // size
            len,
            // flags
            flags.bits(),
        ],
    )?;
    Ok(())
}
pub fn munmap_remote(addrspace_fd: &FdGuardUpper, addr: usize, len: usize) -> Result<()> {
    write_usizes(
        addrspace_fd,
        [
            // op
            syscall::flag::ADDRSPACE_OP_MUNMAP,
            // address
            addr,
            // size
            len,
        ],
    )?;
    Ok(())
}
pub fn munmap_transfer(
    src: &FdGuardUpper,
    dst: &FdGuardUpper,
    src_addr: usize,
    dst_addr: usize,
    len: usize,
    flags: MapFlags,
) -> Result<()> {
    write_usizes(
        dst,
        [
            // op
            syscall::flag::ADDRSPACE_OP_TRANSFER,
            // fd
            src.as_raw_fd(),
            // "offset" (source address)
            src_addr,
            // address
            dst_addr,
            // size
            len,
            // flags
            (flags | MapFlags::MAP_FIXED_NOREPLACE).bits(),
        ],
    )?;
    Ok(())
}
fn pread_all(fd: &FdGuardUpper, offset: u64, buf: &mut [u8]) -> Result<()> {
    fd.lseek(offset as isize, SEEK_SET)?;

    let mut total_bytes_read = 0;

    while total_bytes_read < buf.len() {
        total_bytes_read += match fd.read(&mut buf[total_bytes_read..])? {
            0 => return Err(Error::new(ENOEXEC)),
            bytes_read => bytes_read,
        }
    }
    Ok(())
}

pub struct MmapGuard<'a> {
    fd: &'a FdGuardUpper,
    base: usize,
    size: usize,
}
impl<'a> MmapGuard<'a> {
    pub fn map(fd: &'a FdGuardUpper, map: &Map) -> Result<Self> {
        let base = unsafe { syscall::fmap(fd.as_raw_fd(), map)? };
        Ok(Self {
            fd,
            size: map.size,
            base,
        })
    }
    pub fn remap(&mut self, offset: usize, mut flags: MapFlags) -> Result<()> {
        flags.remove(MapFlags::MAP_FIXED_NOREPLACE);
        flags.insert(MapFlags::MAP_FIXED);

        let _new_base = unsafe {
            syscall::fmap(
                self.fd.as_raw_fd(),
                &Map {
                    offset,
                    size: self.size,
                    flags,
                    address: self.base,
                },
            )?
        };

        Ok(())
    }
    #[expect(clippy::mut_from_ref)]
    pub unsafe fn map_mut_anywhere(
        fd: &'a FdGuardUpper,
        offset: usize,
        size: usize,
    ) -> Result<(Self, &'a mut [u8])> {
        let mut this = Self::map(
            fd,
            &Map {
                size,
                offset,
                address: 0,
                flags: PROT_READ | PROT_WRITE,
            },
        )?;
        let slice = unsafe { &mut *this.as_mut_ptr_slice() };

        Ok((this, slice))
    }
    pub fn addr(&self) -> usize {
        self.base
    }
    #[expect(clippy::len_without_is_empty, reason = "this len() is not costly")]
    pub fn len(&self) -> usize {
        self.size
    }
    pub fn as_mut_ptr_slice(&mut self) -> *mut [u8] {
        core::ptr::slice_from_raw_parts_mut(self.base as *mut u8, self.size)
    }
    pub fn take(mut self) {
        self.size = 0;
    }
}
impl<'a> Drop for MmapGuard<'a> {
    fn drop(&mut self) {
        if self.size != 0 {
            let _ = unsafe { syscall::funmap(self.base, self.size) };
        }
    }
}

pub(crate) struct FileBufReader {
    fd: usize,
    buf: [u8; 8192],
    pos: usize,
    cap: usize,
}

impl FileBufReader {
    pub fn from_fd(fd: usize) -> FileBufReader {
        FileBufReader {
            fd,
            buf: [0; 8192],
            pos: 0,
            cap: 0,
        }
    }
}

impl FileBufReader {
    pub fn read_le_u64(&mut self) -> Result<Option<u64>> {
        if self.pos >= self.cap {
            debug_assert!(self.pos == self.cap);
            self.cap = syscall::read(self.fd, &mut self.buf)?;
            self.pos = 0;
        }

        if self.cap == 0 {
            return Ok(None);
        }

        if self.cap - self.pos < 8 {
            unreachable!();
        }

        let num = u64::from_le_bytes(self.buf[self.pos..self.pos + 8].try_into().unwrap());

        self.pos += 8;

        Ok(Some(num))
    }
}
#[repr(transparent)]
pub struct FdGuard<const UPPER: bool = false> {
    fd: usize,
}
pub type FdGuardUpper = FdGuard<true>;
impl FdGuard<false> {
    #[inline]
    pub fn new(fd: usize) -> Self {
        Self { fd }
    }
    #[inline]
    pub fn open<T: AsRef<str>>(path: T, flags: usize) -> Result<Self> {
        open(path, flags).map(Self::new)
    }

    #[inline]
    pub fn open_into_upper<T: AsRef<str>>(path: T, flags: usize) -> Result<FdGuardUpper> {
        crate::sys::open_into_upper(path, flags)
            .map(FdGuard::new)?
            .to_upper()
    }

    #[inline]
    pub fn to_upper(self) -> Result<FdGuardUpper> {
        // Move to upper table if necessary
        let fd = if self.fd & syscall::UPPER_FDTBL_TAG == 0 {
            let fd = crate::sys::fdcntl(
                self.fd,
                None,
                syscall::FileTableVerb::Move,
                syscall::UPPER_FDTBL_TAG,
            )?;
            self.take();
            fd
        } else {
            self.take()
        };
        Ok(FdGuard::<true> { fd })
    }

    // Not implemented for UPPER to prevent misuse
    #[inline]
    pub fn as_c_fd(&self) -> Option<i32> {
        i32::try_from(self.fd).ok()
    }
}
impl<const UPPER: bool> FdGuard<UPPER> {
    #[inline]
    pub fn openat<T: AsRef<str>>(
        &self,
        path: T,
        flags: usize,
        fcntl_flags: usize,
    ) -> Result<FdGuard<false>> {
        crate::sys::openat(self.fd, path, flags, fcntl_flags).map(FdGuard::new)
    }
    #[inline]
    pub fn openat_into_upper<T: AsRef<str>>(
        &self,
        path: T,
        flags: usize,
        fcntl_flags: usize,
    ) -> Result<FdGuardUpper> {
        crate::sys::openat_into_upper(self.fd, path, flags, fcntl_flags)
            .map(FdGuard::new)?
            .to_upper()
    }

    #[inline]
    pub fn dup(&self, buf: &[u8]) -> Result<FdGuard<false>> {
        crate::sys::dup(self.fd, buf).map(FdGuard::new)
    }

    #[inline]
    pub fn dup_into_upper(&self, buf: &[u8]) -> Result<FdGuardUpper> {
        crate::sys::dup_into_upper(self.fd, buf)
            .map(FdGuard::new)?
            .to_upper()
    }

    #[inline]
    pub fn fcntl(&self, cmd: usize, arg: usize) -> Result<usize> {
        crate::sys::fcntl(self.fd, cmd, arg)
    }

    #[inline]
    pub fn fstat(&self, stat: &mut syscall::Stat) -> Result<usize> {
        fstat(self.fd, stat)
    }

    #[inline]
    pub fn lseek(&self, offset: isize, whence: usize) -> Result<usize> {
        syscall::lseek(self.fd, offset, whence)
    }

    #[inline]
    pub fn read(&self, buf: &mut [u8]) -> Result<usize> {
        syscall::read(self.fd, buf)
    }

    #[inline]
    pub fn write(&self, buf: &[u8]) -> Result<usize> {
        syscall::write(self.fd, buf)
    }

    #[inline]
    pub fn call_ro(&self, payload: &mut [u8], flags: CallFlags, metadata: &[u64]) -> Result<usize> {
        crate::sys::sys_call_ro(self.fd, payload, flags, metadata)
    }

    #[inline]
    pub fn call_wo(&self, payload: &[u8], flags: CallFlags, metadata: &[u64]) -> Result<usize> {
        crate::sys::sys_call_wo(self.fd, payload, flags, metadata)
    }

    #[inline]
    pub fn call_rw(&self, payload: &mut [u8], flags: CallFlags, metadata: &[u64]) -> Result<usize> {
        crate::sys::sys_call_rw(self.fd, payload, flags, metadata)
    }

    #[inline]
    pub fn as_raw_fd(&self) -> usize {
        self.fd
    }

    #[inline]
    pub fn take(self) -> usize {
        let fd = self.fd;
        core::mem::forget(self);
        fd
    }
}
impl<const UPPER: bool> Drop for FdGuard<UPPER> {
    #[inline]
    fn drop(&mut self) {
        let _ = crate::sys::close(self.fd);
    }
}
impl Debug for FdGuard<false> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "[fd {}]", self.fd)
    }
}
impl Debug for FdGuardUpper {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "[fd upper {}]", self.fd & !syscall::UPPER_FDTBL_TAG)
    }
}
pub fn create_set_addr_space_buf(
    space: usize,
    ip: usize,
    sp: usize,
) -> [u8; size_of::<usize>() * 3] {
    let mut buf = [0u8; size_of::<usize>() * 3];
    buf.copy_from_slice([space, sp, ip].map(usize::to_ne_bytes).as_flattened());
    buf
}
pub fn create_set_addr_space_buf_for_fork(
    space: usize,
    ip: usize,
    sp: usize,
    arg1: usize,
) -> [u8; size_of::<usize>() * 4] {
    let mut buf = [0u8; size_of::<usize>() * 4];
    buf.copy_from_slice([space, sp, ip, arg1].map(usize::to_ne_bytes).as_flattened());
    buf
}

/// Spawns a new context which will not share the same address space as the current one. File
/// descriptors from other schemes are reobtained with `dup`, and grants referencing such file
/// descriptors are reobtained through `fmap`. Other mappings are kept but duplicated using CoW.
pub fn fork_impl(args: &ForkArgs<'_>) -> Result<usize> {
    let old_mask = crate::signal::get_sigmask()?;
    let pid = unsafe {
        Error::demux(__relibc_internal_fork_wrapper(
            core::ptr::from_ref::<ForkArgs>(args) as usize,
        ))?
    };

    if pid == 0 {
        crate::signal::set_sigmask(Some(old_mask), None)?;
    }
    Ok(pid)
}

pub enum ForkArgs<'a> {
    Init {
        this_thr_fd: &'a FdGuardUpper,
        auth: &'a FdGuard,
        name: &'a str,
    },
    Managed,
}

pub fn fork_inner(initial_rsp: *mut usize, args: &ForkArgs) -> Result<usize> {
    let (cur_filetable_fd, new_filetable_fd, new_proc_fd, new_thr_fd, new_pid);

    {
        let cur_thr_fd = match args {
            ForkArgs::Init { this_thr_fd, .. } => this_thr_fd,
            ForkArgs::Managed => RtTcb::current().thread_fd(),
        };
        let NewChildProc {
            proc_fd,
            thr_fd,
            pid,
        } = new_child_process(args)?;
        new_proc_fd = proc_fd;
        new_thr_fd = thr_fd;
        new_pid = pid;

        // Copy existing files into new file table, but do not reuse the same file table (i.e. new
        // parent FDs will not show up for the child).
        let scratchpad = {
            cur_filetable_fd = cur_thr_fd.dup_into_upper(b"filetable-binary")?;
            new_filetable_fd = cur_filetable_fd.dup_into_upper(b"copy")?;

            // This must be done before the address space is copied.
            let proc_fd = new_proc_fd.as_ref().map_or(usize::MAX, |p| p.as_raw_fd());
            //let _ = syscall::write(1, alloc::format!("FDTBL{}PROC{}THR{}\n", *cur_filetable_fd, proc_fd, *new_thr_fd).as_bytes());

            ForkScratchpad {
                cur_filetable_fd: cur_filetable_fd.as_raw_fd(),
                new_filetable_fd: new_filetable_fd.as_raw_fd(),
                new_proc_fd: proc_fd,
                new_thr_fd: new_thr_fd.as_raw_fd(),
            }
        };
        #[cfg(any(
            target_arch = "x86_64",
            target_arch = "aarch64",
            target_arch = "riscv64"
        ))]
        let arg1 = {
            let scratchpad_ptr: *const ForkScratchpad = &raw const scratchpad;
            scratchpad_ptr as usize
        };
        #[cfg(any(target_arch = "x86", target_arch = "arm"))]
        unsafe {
            // AArch32 has no extra argument in the ProcScheme address-space
            // handoff. Keep the child scratchpad in the reserved stack area.
            let scratchpad_ptr = initial_rsp.cast::<ForkScratchpad>();
            scratchpad_ptr.write(scratchpad);
        }

        // CoW-duplicate address space.
        {
            let new_addr_space_sel_fd = new_thr_fd.dup_into_upper(b"current-addrspace")?;

            let cur_addr_space_fd = cur_thr_fd.dup_into_upper(b"addrspace")?;
            let new_addr_space_fd = cur_addr_space_fd.dup_into_upper(b"exclusive")?;

            let mut grant_desc_buf = [GrantDesc::default(); 16];
            loop {
                let bytes_read = {
                    let buf = unsafe {
                        core::slice::from_raw_parts_mut(
                            grant_desc_buf.as_mut_ptr().cast(),
                            grant_desc_buf.len() * size_of::<GrantDesc>(),
                        )
                    };
                    cur_addr_space_fd.read(buf)?
                };
                if bytes_read == 0 {
                    break;
                }

                let grants = &grant_desc_buf[..bytes_read / size_of::<GrantDesc>()];

                for grant in grants {
                    if !grant.flags.contains(GrantFlags::GRANT_SCHEME)
                        || !grant.flags.contains(GrantFlags::GRANT_SHARED)
                    {
                        continue;
                    }

                    let buf;

                    // TODO: write! using some #![no_std] Cursor type (tracking the length)?
                    #[cfg(target_pointer_width = "64")]
                    {
                        //buf = *b"grant-fd-AAAABBBBCCCCDDDD";
                        //write!(&mut buf, "grant-fd-{:>016x}", grant.base).unwrap();
                        buf = alloc::format!("grant-fd-{:>016x}", grant.base).into_bytes();
                    }

                    #[cfg(target_pointer_width = "32")]
                    {
                        //buf = *b"grant-fd-AAAABBBB";
                        //write!(&mut buf[..], "grant-fd-{:>08x}", grant.base).unwrap();
                        buf = alloc::format!("grant-fd-{:>08x}", grant.base).into_bytes();
                    }

                    let grant_fd = cur_addr_space_fd.dup_into_upper(&buf)?;

                    let mut flags = MAP_SHARED | MAP_FIXED_NOREPLACE;

                    flags.set(PROT_READ, grant.flags.contains(GrantFlags::GRANT_READ));
                    flags.set(PROT_WRITE, grant.flags.contains(GrantFlags::GRANT_WRITE));
                    flags.set(PROT_EXEC, grant.flags.contains(GrantFlags::GRANT_EXEC));

                    mmap_remote(
                        &new_addr_space_fd,
                        &grant_fd,
                        grant.offset as usize,
                        grant.base,
                        grant.size,
                        flags,
                    )?;
                }
            }
            #[cfg(any(
                target_arch = "x86_64",
                target_arch = "aarch64",
                target_arch = "riscv64"
            ))]
            let buf = create_set_addr_space_buf_for_fork(
                new_addr_space_fd.as_raw_fd(),
                __relibc_internal_fork_ret as *const () as usize,
                initial_rsp as usize,
                arg1,
            );
            #[cfg(any(target_arch = "x86", target_arch = "arm"))]
            let buf = create_set_addr_space_buf(
                new_addr_space_fd.as_raw_fd(),
                __relibc_internal_fork_ret as *const () as usize,
                initial_rsp as usize,
            );
            new_addr_space_sel_fd.write(&buf)?;
        }
        {
            // Reuse the same sigaltstack and signal entry (all memory will be re-mapped CoW later).
            //
            // Do this after the address space is cloned, since the kernel will get a shared
            // reference to the TCB and whatever pages stores the signal proc control struct.
            {
                let new_sighandler_fd = new_thr_fd.dup_into_upper(b"sighandler")?;
                new_sighandler_fd.write(&crate::signal::current_setsighandler_struct())?;
            }
            if let Some(ref proc_fd) = new_proc_fd {
                sys_call(
                    proc_fd.as_raw_fd(),
                    CallFlags::empty(),
                    &[ProcCall::SyncSigPctl as u64],
                )?;
                sys_call(
                    new_thr_fd.as_raw_fd(),
                    CallFlags::empty(),
                    &[ThreadCall::SyncSigTctl as u64],
                )?;
            }
        }
        {
            // Copy environment registers.
            let cur_env_regs_fd = cur_thr_fd.dup_into_upper(b"regs/env")?;
            let new_env_regs_fd = new_thr_fd.dup_into_upper(b"regs/env")?;

            let mut env_regs = syscall::EnvRegisters::default();
            cur_env_regs_fd.read(&mut env_regs)?;
            new_env_regs_fd.write(&env_regs)?;
        }
    }
    // TODO: This shouldn't be opt-in, make sure in the kernel that userspace can't create cyclic
    // references to leak fds.
    let (new_filetable_weak_fd, new_filetable_fd_idx) = {
        // TODO: Use file descriptor forwarding or something similar to avoid copying the file
        // table in the kernel.
        let new_filetable_sel_fd = new_thr_fd.dup_into_upper(b"current-filetable")?;
        new_filetable_sel_fd.write(&usize::to_ne_bytes(new_filetable_fd.as_raw_fd()))?;
        // downgrade to a kernel handle with only a Weak reference to the FdTbl
        let weak = new_filetable_fd.dup_into_upper(b"refresh")?;
        let new_filetable_fd_idx = new_filetable_fd.as_raw_fd();

        drop(new_filetable_fd);
        (weak, new_filetable_fd_idx)
    };

    new_filetable_weak_fd.call_wo(
        &new_filetable_weak_fd.as_raw_fd().to_ne_bytes(),
        syscall::CallFlags::FD,
        &[new_filetable_fd_idx as u64],
    )?;

    let start_fd = new_thr_fd.dup_into_upper(b"start")?;
    start_fd.write(&[0])?;
    Ok(new_pid)
}

pub struct NewChildProc {
    pub proc_fd: Option<FdGuardUpper>,

    pub thr_fd: FdGuardUpper,
    pub pid: usize,
}

pub fn new_child_process(args: &ForkArgs<'_>) -> Result<NewChildProc> {
    match *args {
        ForkArgs::Managed => {
            let proc_info = crate::static_proc_info();
            let this_proc_fd = proc_info
                .proc_fd
                .as_ref()
                .expect("cannot use ForkArgs::Managed without an existing proc info");
            let child_proc_fd = this_proc_fd.dup_into_upper(b"fork")?;
            let only_thread_fd = child_proc_fd.dup_into_upper(b"thread-0")?;
            let meta = read_proc_meta(&child_proc_fd)?;
            Ok(NewChildProc {
                proc_fd: Some(child_proc_fd),
                thr_fd: only_thread_fd,
                pid: meta.pid as usize,
            })
        }
        #[cfg(feature = "proc")]
        ForkArgs::Init { .. } => unreachable!(),

        #[cfg(not(feature = "proc"))]
        ForkArgs::Init {
            this_thr_fd: _,
            auth,
            name,
        } => {
            let thr_fd = auth.dup_into_upper(b"new-context")?;
            let buf = syscall::ProcSchemeAttrs {
                pid: 0,
                euid: 0,
                egid: 0,
                prio: !0, // Value is overwritten later
                debug_name: {
                    let mut buf = [0; 32];
                    let len = name.len().min(buf.len());
                    buf[..len].copy_from_slice(&name.as_bytes()[..len]);
                    buf
                },
            };
            let attr_fd = thr_fd
                .dup_into_upper(alloc::format!("auth-{}-attrs", auth.as_raw_fd()).as_bytes())?;
            attr_fd.write(&buf)?;
            Ok(NewChildProc {
                thr_fd,
                pid: 1, // dummy fd to distinguish child from parent
                proc_fd: None,
            })
        }
    }
}

pub unsafe fn make_init(proc_cap: usize) -> (&'static FdGuardUpper, &'static FdGuardUpper) {
    let proc_fd = FdGuard::new(
        crate::sys::openat_into_upper(proc_cap, "init", 0, 0).expect("failed to create init"),
    )
    .to_upper()
    .unwrap();

    crate::sys::sys_call_wo(
        proc_fd.as_raw_fd(),
        &RtTcb::current()
            .thread_fd()
            .dup_into_upper(&[])
            .unwrap()
            .take()
            .to_ne_bytes(),
        syscall::CallFlags::FD,
        &[],
    )
    .expect("failed to assign current thread to init process");

    let managed_thr_fd = proc_fd
        .dup_into_upper(b"thread-0")
        .expect("failed to get managed thread for init");

    let managed_thr_fd = unsafe { (*RtTcb::current().thr_fd.get()).insert(managed_thr_fd) };

    unsafe {
        STATIC_PROC_INFO.get().write(crate::StaticProcInfo {
            pid: 1,
            proc_fd: Some(proc_fd),
        })
    };
    *DYNAMIC_PROC_INFO.lock() = crate::DynamicProcInfo {
        pgid: 1,
        ruid: 0,
        euid: 0,
        suid: 0,
        rgid: 0,
        egid: 0,
        sgid: 0,
        ns_fd: None,
    };
    (
        unsafe { (*STATIC_PROC_INFO.get()).proc_fd.as_ref().unwrap() },
        managed_thr_fd,
    )
}
pub(crate) static STATIC_PROC_INFO: SyncUnsafeCell<StaticProcInfo> =
    SyncUnsafeCell::new(StaticProcInfo {
        pid: 0,
        proc_fd: None,
    });
