# AArch32 CRT0 entry

## Scope

This change adds the ARM-state `_start` entry point to the existing CRT0
static library. It is a cross-build milestone, not a complete Redox ARMv7
userspace runtime.

The selected first userspace ABI follows the kernel port's documented
AArch32 little-endian, 32-bit, base EABI procedure-call convention. This
change does not enable VFP argument passing or add a new compiler target
triple.

## Entry contract

The entry point assumes a process creator has already mapped a valid initial
userspace stack. The conventional stack payload begins at the incoming
`SP`:

- `argc` as a 32-bit word;
- `argv` pointers followed by a null pointer;
- `envp` pointers followed by a null pointer;
- auxiliary-vector key/value pairs terminated by `(AT_NULL, 0)`.

At entry, `r0-r12` are not consumed as arguments. The assembly preserves the
incoming stack pointer in `r0`, aligns the active stack down to an 8-byte
boundary as required at an AAPCS32 public call boundary, and calls the
existing `relibc_crt0` wrapper. That wrapper calls `relibc_start_v1`.

This is deliberately written in ARM state. It does not infer or change the
Thumb state from an incoming link register.

## Kernel bootstrap boundary

The paired kernel's current first userspace bootstrap deliberately starts
without a stack. Its initial ELF maps its own stack with `SYS_FMAP`. Therefore
the new CRT0 entry must not be wired directly into that bootstrap image until
the kernel or an earlier loader stage constructs the conventional initial
stack and auxiliary vector.

The companion bootloader smoke invokes CRT0 in a separately created Proc
context after explicitly preparing an AAPCS32 initial stack. This isolates
the CRT0 contract from the first-bootstrap no-stack contract.

## Remaining runtime work

- `redox-rt/src/arch/` still has no ARM backend.
- The proposed `armv7-unknown-redox` name is not an already-supported Rust
  target triple. No target JSON, relibc sysroot or compiler toolchain is
  introduced here.
- The full `relibc_start_v1` path expects Redox auxv capabilities and a
  working runtime, including thread and filetable state. This change only
  supplies the architecture entry shim.
- Dynamic linking, TLS, signals, fork/exec and libc process startup are not
  claimed as implemented.

## Build validation

The new workflow cross-builds the existing CRT0 crate for the Rust
`armv7a-none-eabi` bare-metal target using the repository-pinned nightly.
It verifies that the resulting archive exports `_start` and
`relibc_crt0`, and preserves disassembly for ABI inspection.

A passing bare-metal CRT0 build does not by itself prove compatibility with
the future Redox userspace target or a full process launch.
