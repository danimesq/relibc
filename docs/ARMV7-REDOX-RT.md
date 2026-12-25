# AArch32 Redox runtime integration

## Current integration slice

This branch builds on the independently-tested AArch32 CRT0 entry and adds
an ARMv7 architecture selection to `redox-rt`, plus the AArch32 thread-pointer
activation/deactivation path used by the production Relibc startup and exec
paths. The syscall dependency is pinned to the AArch32-capable
`danimesq/kernel` fork revision `19f03ccea95c`. A small vendored copy of
upstream `libc 0.2.192` supplies the Redox AArch32 `mcontext_t` layout
missing upstream. Its 68-byte opaque register payload matches the kernel's
17-word `IntRegisters` frame, and compile-time assertions pin the context
size and offset. This is a layout declaration only; it does not enable ARM
signal delivery. The cross-check also pins
Redox's maintained `redox-os/liblibc` compatibility mirror at
`a2956cf6b520`, because upstream `libc 0.2.191` does not define
`mcontext_t` for AArch32 Redox. This is a build compatibility measure only;
the AArch32 `ucontext_t/mcontext_t` layout still needs a dedicated ABI
definition and signal tests before signal support can be enabled.

The initial PR #3 workflow generated a compile-only AArch32 Redox target
from the pinned compiler's `armv7a-none-eabi` spec and retained its soft-float
ABI. The follow-up in PR #6 replaces that bridge with Rust's
`armv7-unknown-linux-gnueabihf` target properties, switches the LLVM triple
to `armv7-unknown-redox`, and preserves the hard-float ABI. This JSON target
is still only a validation bridge, not an official built-in Rust target or a
complete production sysroot. The maintained Redox Rust source patch in
`/redox` adds the built-in target for the eventual packaged toolchain.

The runtime obtains its process capabilities from the existing Redox auxv:

- `AT_REDOX_THR_FD` for the current thread capability;
- `AT_REDOX_PROC_FD` for the process capability;
- `AT_REDOX_FILETABLE_FD` for the current file table;
- namespace and CWD capabilities where present.

The existing `redox-rt::proc::fexec_impl` already emits the AArch32-sized
initial stack in the conventional order: `argc`, `argv` plus NULL, `envp`
plus NULL, then auxv key/value words terminated by `(AT_NULL, 0)`. It also
includes the Redox capability entries above. This branch preserves that
existing exec protocol rather than changing the kernel/userspace handoff ABI
without a paired migration.

## Deliberate boundaries

- The initial kernel bootstrap remains a separate no-stack entry path. It
  must receive its own mapped, aligned initial stack in a paired kernel change;
  this work does not silently change the already-working bootstrap contract.
- The AArch32 signal save/restore trampoline is not implemented here and is
  intentionally not registered during ARM startup.
- The custom Redox userspace target/sysroot, full dynamic-linker/TLS
  execution under QEMU, and complete signal/thread conformance remain
  separate acceptance gates. The current TLS layout invariants, static DTV
  regression, and host-controlled C/C++ thread-isolation fixtures are
  documented in `docs/ARMV7-TLS-VALIDATION.md`. A successful cross-build or
  host fixture run is not a claim that the full libc is ready.

## Validation

The paired workflow cross-checks `redox-rt` and `generic-rt` for the existing
AArch32 `armv7a-none-eabi` compiler target. This validates architecture
selection and compilation; QEMU execution of the production
`relibc_start_v1` path remains the next acceptance gate.
