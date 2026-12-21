# AArch32 TLS layout and validation

## Variant I address contract

The AArch32 Redox runtime uses TLS Variant I. The active thread pointer (TP)
is the beginning of the TCB allocation. The TCB occupies the first page, and
the static TLS blocks follow it:

```text
TP / tcb_ptr
  |
  v
+----------------------+----------------------+--------------------+
| TCB page              | TLS module 1         | TLS module 2 ...   |
+----------------------+----------------------+--------------------+
                       ^
                       |
                       TLS_START = TP + PAGE_SIZE
```

Keep these offsets distinct:

- The `tls_offset` argument passed into a DSO constructor is the start of
  that DSO's TLS module relative to `TLS_START`. It is the cumulative end
  offset of the previously allocated static TLS modules.
- `Master.offset` is the aligned end of the current module relative to
  `TLS_START`. The next module starts at this offset.
- `DSO::tls_offset` is the start of the current module relative to TP. For
  AArch32 it is `PAGE_SIZE + tls_offset`.

The last value is consumed by TP-relative relocations and by DTV setup. It
must not be added to `TLS_START` a second time.

For a module whose TLS area offset is `module_offset`:

```text
DTV[module_id - 1] = TP + PAGE_SIZE + module_offset
```

The DTV entry points to the first byte of the module's TLS block. The
`ti_offset` passed to `__tls_get_addr` is then added to that base:

```text
__tls_get_addr({ module_id, ti_offset })
    = DTV[module_id - 1] + ti_offset
```

The AArch32 `R_ARM_TLS_TPOFF32` relocation is TP-relative. The static
relocation path therefore writes the symbol's TP-relative address using
`DSO::tls_offset + symbol.value + addend`. The TP base, the DTV module
base, and a TLS symbol offset are different coordinates; mixing them is the
page-sized error this test suite guards against.

## Implementation invariants

- `Tcb::generic.tcb_ptr` is the allocation base and is the TP value activated
  by the Redox AArch32 runtime.
- `DSO::new` and `DSO::from_raw` construct the AArch32
  `DSO::tls_offset` with `arm_tls_offset_from_tp`.
- The initial static DTV entries are based on TP with
  `arm_static_tls_dtv_entry`, not on `TLS_START`.
- `Tcb::copy_masters` still copies each PT_TLS image into the static TLS
  area using offsets relative to `TLS_START`. Those copy offsets must not
  be changed to TP-relative offsets.
- A DSO loaded with `dlopen` is added to the thread's master list. Its TLS
  block is allocated lazily the first time `__tls_get_addr` resolves it.

## Regression coverage

### Pure address-layout test

`src/ld_so/tls_layout.rs` has no runtime dependencies and is tested directly
with `rustc --test`. It checks the first and a subsequent TLS module and
asserts both that:

1. `TP + PAGE_SIZE + module_offset` is the expected module start; and
2. `TLS_START + (PAGE_SIZE + module_offset)`, the old double-page formula,
   is not the same address.

The AArch32 workflow executes this test without starting Relibc's pthread
runtime on the host.

### Initial executable TLS

`tests/tls.c` defines one `_Thread_local` variable in `.tbss` and another
in `.tdata`. It verifies their initial values in a new thread and verifies
that writes in that thread do not change the original thread's values.

`tests/dlfcn.c` additionally opens the main executable with `dlopen(NULL)`
and resolves both exported TLS symbols with `dlsym`. This specifically
exercises `__tls_get_addr` against the initially loaded executable's DTV
entry, rather than only exercising direct compiler-generated TLS access.
It verifies separate TLS addresses and independent initial values in a
worker thread.

### Dynamic TLS from shared libraries

The same `dlfcn` test resolves `tls_var` from `sharedlib.so` and
`sharedlib_cpp.so`. It modifies the main thread's value, resolves and
modifies the same symbol in a worker, then verifies that the main thread's
value did not change and that the worker received its own initial value.
The C++ shared object also retains its existing dynamic-initialization smoke
variable, which is read by its exported `print` function.

### CI split

The workflow has three independent validation jobs:

- `tls-fixture-control` builds and executes the C/C++ fixtures with the
  host runtime and compares their output against the expected files. This
  validates the fixtures and their assertions, not Relibc's implementation.
- `armv7-tls-layout` runs the pure address-layout regression.
- `redox-rt-armv7` checks the AArch32 runtime backend, builds the
  experimental Redox target's production Relibc startup and checks
  formatting.

The host control is not evidence that the Relibc AArch32 implementation has
executed these TLS tests. It is a reproducible control for the test programs
while the target runtime is being brought up.

## Remaining acceptance gate

The current AArch32 CI does not yet boot the production Relibc startup and
execute `tests/tls.c` or `tests/dlfcn.c` under QEMU/Redox. The existing
kernel QEMU path reaches the scheduler, while the bootloader's CRT0 Proc
smoke uses a test-only `relibc_start_v1` bridge. Neither is yet an end-to-end
Relibc TLS run.

The remaining integration gate is to build a Redox AArch32 userspace sysroot,
launch a process through the production `relibc_start_v1` and exec/auxv path,
then execute the static and dynamic TLS tests under the real kernel. That
run must cover the initial executable DTV, a subsequently loaded DSO, C and
C++ TLS, and a newly created thread.

## Separate alignment audit item

The current dynamic TLS allocator in `__tls_get_addr` still constructs its
allocation layout with a fixed 16-byte alignment and has a FIXME for
`Master.align`. This is independent of the page-sized DTV bug. A follow-up
must preserve the actual `PT_TLS.p_align` for every module, validate the
alignment and segment size, and test a module whose TLS alignment exceeds
16 bytes before claiming general dynamic-TLS alignment conformance.
