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

The workflow also generates a compile-only AArch32 Redox target spec from
the pinned compiler's built-in `armv7a-none-eabi` spec using
`scripts/armv7-redox-target-spec.sh`. It changes the target OS/environment
and Redox linker/runtime options while retaining the compiler's soft-float
AArch32 ABI. This is an experimental cross-check target, not an official Rust
target triple or a complete production sysroot.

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


## Exec-stack integration evidence — 2026-12-23

The AArch32 integration workflows for the current Relibc PR #4 head completed successfully:

- Workflow [#51210057164](https://github.com/danimesq/relibc/actions/runs/51210057164): AArch32 pthread-oriented C harness compile.
- Workflow [#51210065083](https://github.com/danimesq/relibc/actions/runs/51210065083): host TLS fixtures, AArch32 TLS layout regression tests, and `redox-rt` AArch32 cross-check.
- Workflow [#51210065163](https://github.com/danimesq/relibc/actions/runs/51210065163): PR-triggered AArch32 harness compile.

These are compile/cross-check results. They do not mean that the C pthread harness or the feature-gated Relibc rollback bridge ran inside the QEMU guest.

The complete production ARMv7 runtime regression is maintained in [danimesq/bootloader#5](https://github.com/danimesq/bootloader/pull/5). Full guest workflow [#51349472531](https://github.com/danimesq/bootloader/actions/runs/51349472531) completed successfully across all seven jobs. Its guest uses two real scheduler-managed kernel Contexts to execute the unmap/transfer/publication-failure race, and it validates replacement preservation, exact grant/frame/Arc accounting, partial-frame rollback, collision, prefix rollback, retry, the production exec child argv/envp/auxv stack, and final Context/address-space reclamation.

Important source boundary: the paired bootloader workflow checked out Relibc/CRT0 commit `9d1708bf235f60dbeb167f86641b671fe17d13b2`. It did not check out this PR's head `e053cab5d7f0facfda207fda50bcba942dc63082` for the guest. Therefore the green guest proves the production kernel/loader/Relibc-CRT0 integration path, while this PR's new bridge and pthread-oriented C harness remain separately validated by their own compile/cross-check workflows only.

The guest artifact [`armv7-full-kernel-qemu-evidence` (ID 17670246901)](https://github.com/danimesq/bootloader/actions/runs/51349472531/artifacts/17670246901) preserves the serial logs/traces, malformed-DTB logs, exact userspace ELF, disassembly and symbol table.
