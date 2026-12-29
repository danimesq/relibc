# ARMv7-A Redox userspace integration status

## Target contract

The H3 userspace target is `armv7-unknown-redox` with ARMv7-A EABI
hard-float, Cortex-A7, VFPv4 and NEON. The Linux hard-float ARMv7 Rust target
is used as the basis for the temporary JSON target in
`scripts/armv7-redox-target-spec.sh`; the script changes the OS to Redox,
selects the relibc environment and preserves the hard-float target properties.

This JSON specification is a validation bridge, not an official built-in
Rust target. The maintained Redox Rust fork still needs its built-in
`armv7-unknown-redox` target before a packaged toolchain can advertise it.

## Existing AArch32 work in the parent PR stack

The parent branches already contain more than compiler-name preparation:

- PR #2 adds the AArch32 process entry to the CRT0 archive. Its CI uses
  `armv7a-none-eabi`, so it proves a bare-metal CRT entry object and symbol
  layout, not a Redox hard-float libc.
- PR #3 adds the first `redox-rt` AArch32 backend, process/fork/clone shims,
  thread-pointer activation through `regs/env`, and the initial Variant I
  TLS address layout. Its original Redox target-spec workflow used the
  soft-float bare-metal target as a bridge. Its signal entry remains an
  explicit stub and is not a working POSIX signal trampoline.
- PR #4 adds the pthread-oriented exec-stack rollback test bridge and C
  harness. Its CI compiles the harness; it does not execute that harness in
  the guest. The separate Bootloader guest run documented in PR #4 checked
  out the parent PR #3 Relibc commit, not PR #4's head.

These distinctions matter: a successful compile-only backend check is not
proof of a complete libc runtime.

## Historical reconciliation after PR #5

PR #5 was merged into `main` at
`58f758ddfb8f9390b90c21efc7fa1bfa5f84a588`. Its original five commits
remain unchanged, including their original timestamps.

The stacked branches now carry that original ancestry through two-parent
merge commits:
- PR #2 sync: `d038be71a9c8755e00a1f70f2bd68b5c4bc34d81`
- PR #3 sync: `37a0c90f918e257dbdc42838d2bb4e36254766ec`
- PR #4 sync: `a8ad24e25b09a9484591914c9745458765468c0a`
- PR #6 reconciliation: `7766e6637e86aad4cd99aef368a115f33cb25f87`

PR #6's reconciliation commit keeps the synchronized PR #3 head as its first
parent and the previous PR #6 head as its second parent. Its tree inherits the
hard-float tool mapping and C flags from the merged PR #5 history. The net
PR #6 diff therefore contains neither a new `config.mk` hard-float block nor
a duplicate `build.rs` flag block. Existing published commits were not
rewritten, rebased, or force-pushed.

## This branch: hard-float and public ARM headers

This follow-up branch is based on PR #3 and prepares the parent runtime line
for the selected H3 ABI:

- Adds the ARMv7 hard-float tool prefix to `config.mk`.
- Applies identical ARMv7-A / VFPv4-NEON / hard-float options to C sources
  compiled by `build.rs`.
- Derives the temporary Redox target from Rust's
  `armv7-unknown-linux-gnueabihf` specification rather than the soft-float
  bare-metal target.
- Registers `arch_arm_user` in the header generator.
- Adds `include/arch/arm/user.h` generation from C declarations and routes
  `include/sys/user.h` through `__arm__`.
- Adds compile-time Rust layout assertions and an ARM cross-compiler
  header-consumer check for general registers, legacy FPA state and VFP state.

The legacy FPA register is represented as three raw 32-bit words, preserving
its 12-byte storage layout. This does not expose C bitfield member names; code
that needs the individual legacy FPA fields must decode those words itself.
The legacy `u_fp0` member is represented as `void *`: it is an opaque pointer
in the Linux ARM UAPI, and this avoids inventing a concrete layout for its
incomplete `user_fp_struct` type. Its pointer size/alignment is preserved,
but the C source-level tag is not re-created by this first header slice.

## Current acceptance boundary

The first complete hard-float cross-check passed in GitHub Actions run
[#193](https://github.com/danimesq/relibc/actions/runs/51805358521). It checked
the AArch32 runtime backend, production Relibc `cargo check`, built a non-empty
`librelibc.a`, generated the ARM header with cbindgen, compiled a C consumer
against that header, and passed formatting. The host TLS fixtures and
AArch32 TLS layout tests also passed.

The next exact head passed in [run #199](https://github.com/danimesq/relibc/actions/runs/51805991191)
after setting the temporary target's LLVM triple to `armv7-unknown-redox`
and preserving the hard-float target options. This run also passed the
production Relibc static-library build and generated-header checks.

The current follow-up adds stronger `struct user` offset assertions and
uses the ARM UAPI type of `u_ar0` (an address-sized `unsigned long`). The
exact current PR head passed all three jobs in
[run #204](https://github.com/danimesq/relibc/actions/runs/51806355220):
AArch32 runtime compilation, production Relibc check/static-library build,
generated ARM headers and C ABI assertions, host TLS fixtures, AArch32 TLS
layout regression and formatting. This is cross-compilation and header-layout
evidence, not runtime behavior on H3.

Remaining runtime work includes:

1. Implement and validate the AArch32 signal save/restore trampoline. The
   current signal entry assembly is a stub and must not be described as
   complete signal support.
2. Audit the dynamic linker and CRT startup end-to-end against the same
   AAPCS32 hard-float ABI, including VFP argument attributes and ELF flags.
3. Verify thread creation, clone return, fork register preservation and TLS
   activation using the actual production Redox process entry.
4. Execute C and Rust smoke programs linked against this ARMv7 relibc build
   under the H3 production boot chain in QEMU TCG.
5. Run the Relibc TLS fixtures and pthread tests inside that guest, not only
   on the host or as cross-compilation checks.

No physical Orange Pi acceptance is claimed here. The H3 graphics/DRM and
HDMI runtime is also a separate workstream from building the Orbital binary.
