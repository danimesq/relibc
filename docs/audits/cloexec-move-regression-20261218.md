# CLOEXEC FileTableVerb::Move audit (2026-12-18)

## Status at 2026-12-18 23:21 America/Sao_Paulo

The live kernel regression is **confirmed**. The initially-clear live control passed in a real Redox VM, and the CLOEXEC-set live test reached `F_GETFD` after a successful `FileTableVerb::Move`, producing exactly `left: 0`, `right: 16777216`. The first end-to-end CI attempt then timed out because the expected `assert_eq!` panic aborts the Redox test process and the guest's `redoxerd`/QEMU shutdown path does not complete. A follow-up test-only commit replaces that assertion with a normal `Result::Err`, preserving the same diagnostic signature so the test harness can exit cleanly. Run #22 is validating the graceful failure classification. No production fix has been applied.

Repository: https://github.com/danimesq/relibc  
Branch: `audit/cloexec-move-regression-20261218`  
Latest source commit at the time of this note: `c227853dde5a29a0fce7397ae81fe1692958e1ee`  
Compare: https://github.com/danimesq/relibc/compare/main...audit/cloexec-move-regression-20261218

The branch preserves its existing history. No reset, force-push, squash, rebase, or destructive history edit was used.

## Question under investigation

Does `FdGuard::to_upper()` preserve `O_CLOEXEC` when `FileTableVerb::Move` transfers a lower/POSIX descriptor into the upper filetable?

The host bookkeeping tests establish that the current Redox-RT metadata transition loses the bit:

- `fdcntl_move_lower_to_upper_keeps_clear_cloexec_clear`: passes.
- `fdcntl_move_failure_rolls_back_destination_and_preserves_source_flags`: passes.
- `fdcntl_move_lower_to_upper_preserves_set_cloexec`: fails with `left: 0`, `right: 16777216`.

The host workflow deliberately recognizes that exact assertion as the expected reproduction. A green host job therefore does not mean that the regression passed.

## Live VM history

All runs below are from the `danimesq/relibc` audit branch and use the pinned Redoxer container:

`redoxos/redoxer@sha256:cc4a8322efcb5272230b1f84f70f72690f675ad5d56cebf235aef7b98c387f68`

- [Run #9](https://github.com/danimesq/relibc/actions/runs/50415583303): host job passed; live job was cancelled after the original 45-minute timeout. The guest booted and started the test binary. The fixture open of `/scheme/sys/uname` failed with `ENOENT`, triggering a panic/abort before `FdGuard::to_upper()`. The guest did not signal QEMU's debug-exit path after the abort, so the Redoxer host process continued waiting for QEMU.
- [Run #10](https://github.com/danimesq/relibc/actions/runs/50426245039): an intermediate workflow-YAML formatting/placement error. Not valid test evidence.
- [Run #12](https://github.com/danimesq/relibc/actions/runs/50426299600): bounded 180-second live diagnostic. `/scheme/null` also returned `ENOENT`; control failed before the move.
- [Run #13](https://github.com/danimesq/relibc/actions/runs/50426851843): `/etc/hostname` returned `ENOENT` in the test process.
- [Run #14](https://github.com/danimesq/relibc/actions/runs/50426867643): standalone `redoxer exec cat /etc/hostname` preflight passed, but the test process still received `ENOENT` for that path. The two execution paths did not resolve the path identically; the precise mechanism has not been established.
- [Run #15](https://github.com/danimesq/relibc/actions/runs/50427285858) and [run #16](https://github.com/danimesq/relibc/actions/runs/50427296300): diagnostic instrumentation initially used `eprintln!` in this `no_std` crate and failed compilation. No VM result from these runs.
- [Run #17](https://github.com/danimesq/relibc/actions/runs/50427516174) and [run #19](https://github.com/danimesq/relibc/actions/runs/50427550602): the test successfully duplicated inherited stdout using `F_DUPFD`. The control then entered `FdGuard::to_upper()`, but `FileTableVerb::Move` returned `EBADF` (`Bad file number`). The test did not reach `F_GETFD` or the post-move filetable assertions. The guest again remained alive after the panic, so the 120-second diagnostic timeout stopped QEMU.
- [Run #20](https://github.com/danimesq/relibc/actions/runs/50428648159): host job passed. The live job was still provisioning its container when this note was written. It adds a discriminating test-only experiment: temporarily replace the global sync handle with a `filetable-binary` handle opened from the test worker's own `thread_fd`, then restore the original handle on scope exit. The result is pending and must not be inferred.

The `audiod` and later `redoxerd`/shell invalid-opcode abort messages were observed in guest logs. The guest did continue far enough to start the test binary, so there is no evidence that the `audiod` abort caused the fixture failures or the later `Move` rejection. Do not disable services without new evidence.

## Current live-test fixture and instrumentation

Path-based fixtures were removed because paths visible to a standalone `redoxer exec` probe were not reliably visible from the test process.

The live tests now duplicate inherited stdout with `F_DUPFD`, which succeeds in the guest and gives the test a valid lower/POSIX descriptor without opening a path. Progress markers use `syscall::write(2, ...)` because `redox-rt` is `no_std`.

The current diagnostic experiment creates a temporary `filetable-binary` handle from `RtTcb::current().thread_fd()` and installs it in `current_filetable().fd` while the test runs. This tests whether the original process-wide sync handle is bound to a different kernel Context than the libtest worker. It is test-only instrumentation, not a proposed production fix.

## Source-level findings and limits

The `danimesq/kernel` fork's `src/scheme/proc.rs` implements `FileTableVerb::Move` in its `ContextHandle::Filetable` call handler. The handler uses the Context captured by the filetable scheme handle and can return `EBADF` if the source descriptor cannot be removed from that Context. The same call path also has earlier `EBADF` exits for missing/invalid scheme handles.

The `danimesq/relibc` fork's `redox-rt/src/thread.rs` explicitly opens `filetable` from the current thread and writes it into a new thread's `current-filetable` selector. The kernel's `CurrentFiletable` selector records an `AwaitingFiletableChange` handle; closing that selector applies the new `Arc<LockedFdTbl>` to the target Context. This is why a worker-local sync-handle experiment is useful, but it does not yet prove that the pinned guest kernel and the checked-out source have identical behavior.

At present, the logs prove:
1. the lower descriptor duplication succeeds;
2. the control reaches `FdGuard::to_upper()`;
3. the move call returns `EBADF`;
4. the control does not reach the post-move checks.

They do **not** yet prove which kernel `EBADF` branch was taken, that `O_CLOEXEC` was lost in the live kernel, or that the host-only regression is reproduced at the kernel boundary.

## Infrastructure changes

- QEMU guest-error logging is enabled with `-d guest_errors` and `-D /tmp/cloexec-qemu.log`.
- The diagnostic limit for each live test was reduced to 120 seconds. Timeout statuses are treated as infrastructure failures, never as the expected CLOEXEC assertion.
- The final live job timeout remains 45 minutes; the diagnostic command-level timeout is what bounds the current investigation.
- The host test still validates the exact expected assertion signature separately from compile, setup, and timeout failures.
- No Redox services have been disabled.
- No production code path has been changed to fix the CLOEXEC behavior.

## Infrastructure/test commits added after the original checkpoint

- `822fd1586b205fd02b399ea5b4da9a6394ae33f1` — `ci: bound and instrument live CLOEXEC VM diagnostics`
- `a6651fd051900190738422d348812fb0593cf737` — `test: use the Redoxer null scheme for live fd moves`
- `418bde347ee6d2ef3bbff0ba82d9b40271488c58` — `ci: fix live Redox diagnostic guards`
- `717c5c239b39e7cf396a94e10f6b43461de62897` — `test: use a rootfs file for live fd moves`
- `1dbc0f8d03c4a3608fbda40cb91acbe8044bff94` — `ci: preflight the live Redox rootfs fixture`
- `41e9c3a946da7cb0c4de88b71ed9c5bb8a7d216b` — `test: trace each live CLOEXEC move stage`
- `f4b9d0ac376e433a321981132d4811cffa6e25dc` — `ci: shorten instrumented live CLOEXEC runs`
- `5329834bbc5d4674cbad39f7cd45ffc3a3da761a` — `test: use inherited fd for live CLOEXEC move`
- `d02c48fae8a3803e8d2efdfda633240b2c4568aa` — `ci: remove obsolete rootfs fixture preflight`
- `362a20416e2f2efe19558c0be54c41dd5a2b2b7c` — `test: clean live CLOEXEC trace helpers`
- `24f7d572bd4863ee7734a5898522897f5002e7e4` — `test: probe worker-local filetable sync handle`

These are infrastructure/diagnostic/test commits only. No commit in this sequence implements the functional fix.

## Next steps

1. Read run #20's complete live log after the job finishes. Look for the worker-local handle marker and whether `Move` returns.
2. If the worker-local handle allows Move to succeed, inspect the captured-context relationship and make the live test use the correct test-thread filetable context without changing production behavior. Then rerun control first and regression second.
3. If it still returns `EBADF`, distinguish failure to resolve the scheme handle from failure to find the source fd in the selected Context. Verify the kernel version actually included in the pinned Redoxer image before drawing conclusions from the current `danimesq/kernel` source.
4. Only after the live control passes, run the CLOEXEC-set test. A live regression is confirmed only if it reaches the post-move checks and fails with exactly `left: 0`, `right: 16777216`.
5. If the live regression passes, investigate the divergence and revise the hypothesis. If it fails before the move or times out, classify it as infrastructure/test-harness failure.
6. Update this note with the run result and next evidence. Do not merge this branch into `main` until the live behavior is understood and the audit has a defensible conclusion.


## Confirmed kernel reproduction and target triple clarification (2026-12-18 23:21 BRT)

The exact Redox Rust target is `x86_64-unknown-redox`, including the final `x`. This is confirmed by `danimesq/redoxer/src/lib.rs` in its `SUPPORTED_TARGETS` list. The guest crash log showed `/root/target/x86_64-unknown-redo` because `danimesq/kernel/src/context/context.rs` defines `CONTEXT_NAME_CAPAC: usize = 32`; the context name is a 32-byte `ArrayString`, while `/root/target/x86_64-unknown-redox` is 33 bytes. The final character is truncated in the displayed process name. It is not a malformed Rust target.

Run #20 ([workflow run](https://github.com/danimesq/relibc/actions/runs/50428648159)) revealed that the test process's `current_filetable().fd` started as `None`. The experiment failed at its own `expect` before it could open a worker-local sync handle. This establishes that the libtest runtime does not initialize the global Redox-RT filetable handle in this test process.

The worker fixture was corrected in commit `36ab1f15b807a8f793ef088b034eb32b941ece61` (`test: initialize worker filetable before live move`):
- duplicate inherited stdout with `F_DUPFD`;
- open `filetable-binary` from `RtTcb::current().thread_fd()`;
- initialize the Redox-RT filetable with `current_filetable().init_from_fd(worker_sync_fd)`, which refreshes kernel descriptor state and populates the local metadata;
- remove the temporary sync handle at test end and restore any previous handle.

Run #21 ([workflow run](https://github.com/danimesq/relibc/actions/runs/50430509888)) is the first complete functional reproduction at the kernel boundary:
- live initially-clear control passed;
- CLOEXEC-set test successfully duplicated the inherited descriptor;
- worker-local filetable initialization completed;
- `F_SETFD` completed;
- `FileTableVerb::Move` returned successfully;
- `F_GETFD` returned and the assertion failed with exactly `left: 0`, `right: 16777216`.

The same log shows the expected assertion panic followed by `redox-rt` abort and an invalid-opcode fault in `redoxerd`; QEMU was then stopped by the 120-second timeout. Thus the functional regression is confirmed, but the workflow did not yet classify it as an expected test failure because panic-abort prevented the Rust test harness from printing `test result: FAILED`.

Commit `c227853dde5a29a0fce7397ae81fe1692958e1ee` (`test: report live CLOEXEC mismatch without aborting guest`) changes the live regression test to return `Result<(), alloc::string::String>`. It reports the same `left/right` values with a normal test failure, checks `F_GETFD`, `FdTblInner::get_fd_flags()` and `iter()`, and avoids panicking for the expected metadata mismatch. Run #22 is validating that the harness and workflow now terminate normally and classify the exact expected failure as a successful reproduction.

This confirms the audit hypothesis at the live-kernel boundary. Stage 2's **functional reproduction criterion is met**. The remaining work is workflow/test-harness cleanup and recording its final clean run status. No functional production fix has been implemented.


## Clean end-to-end CI classification (run #23, 2026-12-18/19)

[Run #23](https://github.com/danimesq/relibc/actions/runs/50431467466), commit `6bd67b2edf60b8bff0acf6a68da2ef20df1cfffc`, completed successfully in both jobs:

- Host bookkeeping job: success. The clear-CLOEXEC control and rollback tests passed; the set-CLOEXEC bookkeeping test reproduced `left: 0`, `right: 16777216`.
- Live Redox VM job: success. The initially-clear live control passed; the set-CLOEXEC live probe then completed normally and emitted the exact marker:
  `CLOEXEC_MOVE_REPRODUCED left: 0 right: 16777216 table: 0 iter: 0`.

The live log also confirms, in order, worker-local filetable initialization, successful `F_SETFD`, successful `FileTableVerb::Move`, successful `F_GETFD`, and zero CLOEXEC bits in both `FdTblInner::get_fd_flags()` and `FdTblInner::iter()`.

### Why this workflow run is green

The live regression is intentionally a *probe*, not an ordinary failing Rust assertion. Runs #21 and #22 conclusively demonstrated that the guest's panic-abort behavior, and then its handling of a nonzero test result, caused `redoxerd` to abort before QEMU could exit normally. Those runs still provided the exact functional evidence, but the CI job ended via its 120-second timeout.

The final probe therefore emits one of two explicit outcomes and returns normally:
- `CLOEXEC_MOVE_REPRODUCED ...`: the bit is missing from `F_GETFD` and both Redox-RT metadata views. The workflow accepts only this exact signature.
- `CLOEXEC_MOVE_PRESERVED ...`: the bit survived. The workflow fails and requires the audit hypothesis to be revised.

The workflow additionally rejects timeout, nonzero Redoxer exit, missing test completion, absent marker, or the preservation marker. Consequently, run #23 being green means the *expected regression was detected and classified*, not that the CLOEXEC behavior passed.

### Stage 2 disposition

The required functional criterion is met: the initially-clear control passed in a real Redox VM, and the set-CLOEXEC case crossed into the real kernel, completed Move and F_GETFD, and reported exactly the missing `O_CLOEXEC` bit. The live kernel behavior confirms the audit hypothesis.

Stage 2's reproduction work is complete. The branch remains unmerged and no production fix has been applied. The next separate work item is to design and implement the functional fix with its own commits, then update the probe expectations so both live tests pass after the fix. Keep the host bookkeeping coverage and failure-rollback test.


## Functional fix and clean end-to-end validation (2026-12-19)

The functional fix was committed separately from the reproduction/audit history:

- Commit: [`cc255aae3725e20fb7d38f0d6e2e7476a1720727`](https://github.com/danimesq/relibc/commit/cc255aae3725e20fb7d38f0d6e2e7476a1720727)
- Message: `fix(redox-rt): preserve CLOEXEC flags across Move`
- Parent: `d8efb433ba3b96bd5938a200ad1b1016529642ed`
- Changed files: `redox-rt/src/sys.rs` and `.github/workflows/cloexec-move-regression.yml`.

### Implementation

`prepare_fdcntl()` now captures the source descriptor flags before staging the destination. For `FileTableVerb::Move` only, it applies those flags to the staged destination metadata after `override_at()`. If applying the flags fails, the destination metadata is rolled back before returning the error. The source remains untouched until the kernel confirms the operation and `commit_fdcntl()` removes it.

`Dup2` continues to initialize the replacement destination without `O_CLOEXEC`; `Swap` remains staged and exchanges flags in `commit_fdcntl()`. The rollback path continues restoring the destination's previous flags, including when the destination existed before the operation.

### Regression coverage

The host metadata suite now contains six tests, all passing:

- set and clear `O_CLOEXEC` across lower-to-upper Move;
- failure rollback with an initially vacant destination;
- failure rollback restoring an existing destination's flags;
- `Dup2` clearing `O_CLOEXEC` on the replaced destination;
- `Swap` exchanging the source and destination metadata.

The live Redox workflow retains both integrated VM checks: the initially-clear control and the CLOEXEC-set regression test. The latter now requires the exact preserved signature rather than accepting the reproduction marker.

### Run #24: functional fix verified

[GitHub Actions Run #24](https://github.com/danimesq/relibc/actions/runs/50483452041), for commit `cc255aae3725e20fb7d38f0d6e2e7476a1720727`, completed successfully in both jobs:

- Host metadata suite: `6 passed; 0 failed`.
- Redox VM initially-clear control: passed.
- Redox VM CLOEXEC-set test: passed after successful `F_SETFD`, `FileTableVerb::Move`, and `F_GETFD`.

The live job emitted:

```text
CLOEXEC_MOVE_PRESERVED left: 16777216 right: 16777216 table: 16777216 iter: 16777216
```

This confirms that `O_CLOEXEC` survives the real lower-to-upper transfer and is visible through `F_GETFD`, `FdTblInner::get_fd_flags()`, and `FdTblInner::iter()`.

The workflow now treats the previous `CLOEXEC_MOVE_REPRODUCED` signature as a failure. A green run therefore means the behavior is fixed, not merely reproduced.

The functional fix remains on `audit/cloexec-move-regression-20261218`; it has not been merged into `main`. No reset, rebase, squash, or force-push was used.
