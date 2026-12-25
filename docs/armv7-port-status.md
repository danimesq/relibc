# 🌈 ARMv7 Redox libc port status

## 🌈 Target ABI

The initial H3 userspace target contract is:

- Rust target: `armv7-unknown-redox`
- ARM architecture: ARMv7-A / Cortex-A7
- C ABI: AAPCS32 EABI hard-float
- FPU baseline: VFPv4 + NEON
- GNU target prefix: `armv7-unknown-redox`

The H3 kernel enables the VFP/NEON coprocessor and saves/restores the VFP
register state across context switches. This allows a hard-float userspace ABI,
provided every userspace object uses the same ABI and the architecture runtime
is completed.

## 🌈 Changes in this preparation branch

- Add `armv7-unknown-redox` tool names to `config.mk`.
- Select a consistent ARMv7-A, NEON/VFPv4, hard-float baseline for C sources.
- Keep the target SONAME on the 32-bit libc convention.

## 🌈 Hard blockers before relibc can compile

The current branch does **not** implement ARMv7 Redox runtime support:

- `redox-rt/src/arch/mod.rs` has no `target_arch = "arm"` module.
- There is no `redox-rt/src/arch/armv7.rs` implementation for process startup,
  clone/thread setup, TLS register access, or ARM-specific runtime helpers.
- The generated user architecture headers include x86, AArch64 and RISC-V,
  but no `arch_arm_user` module.
- The dynamic linker and CRT entry paths still need an AArch32 ABI audit.
- Existing `src/header/setjmp/impl/arm` assembly is not by itself proof that
  the complete libc/runtime is ported.

This PR only prepares compiler naming/flags. It must not be treated as a
successful ARMv7 libc build.

## 🌈 Required next implementation

1. Add the AArch32 Redox runtime module and thread/TLS operations, matching the
   kernel's AAPCS32 exec stack, thread startup ABI and user TLS register.
2. Add the ARM user register/header definitions and setjmp/longjmp wiring.
3. Audit CRT0, dynamic linker, atomics, signal context and syscall wrappers.
4. Build with the H3 Rust/GCC target and inspect ELF class, machine, EABI and
   VFP argument attributes.
5. Run libc unit tests and a small C/Rust program through the production H3
   SD/U-Boot/loader path under QEMU TCG before attempting physical hardware.
