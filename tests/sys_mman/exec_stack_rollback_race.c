#define _GNU_SOURCE

/*
 * Deterministic regression for the ARMv7 exec-stack publication/rollback race.
 *
 * The main thread is the exec writer. A real sibling pthread waits at the
 * kernel's post-map/pre-publication rendezvous, then uses a retained duplicate
 * of the exact destination FileDescription created by fexec_impl to unmap the
 * stack range and install a replacement grant. The forced publication failure
 * then drives the production rollback.
 *
 * Acceptance:
 * - the replacement grant remains in the same destination address space;
 * - the retained descriptor remains usable after fexec_impl drops its handle;
 * - the process can retry exec after the failed attempt.
 */
#include <errno.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <unistd.h>

#if defined(__arm__)

extern int redox_rt_test_arm_exec_publish_pause(void);
extern int redox_rt_test_fail_next_exec_publish(void);
extern int redox_rt_test_fail_next_exec_stack_frame_after_one(void);
extern int redox_rt_test_wait_exec_publish_pause(void);
extern int redox_rt_test_release_exec_publish_pause(void);
extern int redox_rt_test_retain_exec_destination_addrspace(void);
extern int redox_rt_test_unmap_exec_stack_range(void);
extern int redox_rt_test_map_exec_stack_replacement(uintptr_t source_address);
extern int redox_rt_test_exec_stack_replacement_present(void);
extern int redox_rt_test_read_exec_rollback_stats(uintptr_t *out, size_t count);
extern int redox_rt_test_unmap_exec_stack_replacement(void);
extern int redox_rt_test_close_exec_destination_addrspace(void);

static pthread_barrier_t ready_barrier;
static int worker_status = 0;
static void *replacement_source_page = MAP_FAILED;

static void fail(const char *operation, int error) {
    fprintf(stderr, "exec-stack-rollback-race: %s failed: errno=%d\n",
            operation, error);
    _exit(EXIT_FAILURE);
}

static void check_probe(const char *operation, int status) {
    if (status != 0)
        fail(operation, status);
}

static void *replacement_worker(void *unused) {
    (void)unused;

    int barrier_status = pthread_barrier_wait(&ready_barrier);
    if (barrier_status != 0 && barrier_status != PTHREAD_BARRIER_SERIAL_THREAD) {
        worker_status = barrier_status;
        return NULL;
    }

    /*
     * The runtime helper opens the rendezvous using this worker's own TCB
     * thread capability. It does not borrow the main thread's auxv descriptor.
     */
    int status = redox_rt_test_wait_exec_publish_pause();
    if (status != 0) {
        worker_status = status;
        (void)redox_rt_test_release_exec_publish_pause();
        return NULL;
    }

    /*
     * Retain the exact in-flight destination FileDescription. An empty dup
     * payload clones that descriptor rather than asking ProcScheme to create
     * a new "empty" address space.
     */
    status = redox_rt_test_retain_exec_destination_addrspace();
    if (status != 0) {
        worker_status = status;
        (void)redox_rt_test_release_exec_publish_pause();
        return NULL;
    }

    /* Exercise the ordinary AddrSpace write ABI while the writer is paused. */
    status = redox_rt_test_unmap_exec_stack_range();
    if (status != 0) {
        worker_status = status;
        (void)redox_rt_test_release_exec_publish_pause();
        return NULL;
    }

    status = redox_rt_test_map_exec_stack_replacement((uintptr_t)replacement_source_page);
    if (status != 0) {
        worker_status = status;
        (void)redox_rt_test_release_exec_publish_pause();
        return NULL;
    }

    status = redox_rt_test_release_exec_publish_pause();
    if (status != 0)
        worker_status = status;

    return NULL;
}

int main(void) {
    /*
     * Allocate and dirty a private source page before exec. The sibling will
     * transfer this exact grant into the inactive exec destination. Because
     * it is already allocated while the exec stack is later built, its frame
     * cannot alias the original exec-stack frame.
     */
    replacement_source_page = mmap(NULL, 4096, PROT_READ | PROT_WRITE,
                                   MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (replacement_source_page == MAP_FAILED)
        fail("mmap replacement source page", errno);
    *(volatile unsigned char *)replacement_source_page = 0x5a;

    check_probe("arm publication rendezvous",
                redox_rt_test_arm_exec_publish_pause());
    check_probe("arm publication failpoint",
                redox_rt_test_fail_next_exec_publish());

    int status = pthread_barrier_init(&ready_barrier, NULL, 2);
    if (status != 0)
        fail("pthread_barrier_init", status);

    pthread_t worker;
    status = pthread_create(&worker, NULL, replacement_worker, NULL);
    if (status != 0)
        fail("pthread_create", status);

    status = pthread_barrier_wait(&ready_barrier);
    if (status != 0 && status != PTHREAD_BARRIER_SERIAL_THREAD)
        fail("pthread_barrier_wait", status);

    char *const argv[] = { (char *)"/bin/true", NULL };
    char *const envp[] = { NULL };

    errno = 0;
    execve("/bin/true", argv, envp);

    /* The independent publication failpoint must be the observed failure. */
    if (errno != ENOMEM)
        fail("execve forced publication failure", errno);

    status = pthread_join(worker, NULL);
    if (status != 0)
        fail("pthread_join", status);
    if (worker_status != 0)
        fail("replacement worker", worker_status);

    /*
     * Inspect the grant table through the same retained AddrSpace handle.
     * The exact base+size pair must still exist after the failed exec writer
     * has returned and its original descriptor has been dropped.
     */
    int present = redox_rt_test_exec_stack_replacement_present();
    if (present != 1)
        fail("replacement grant was not preserved", present < 0 ? -present : EFAULT);

    puts("EXEC-STACK-ROLLBACK-REGRESSION: replacement grant preserved");

    /*
     * The kernel records the baseline immediately before mapping the exec
     * stack, then records global frame counts and Arc references after the
     * rollback. Because the sibling deliberately leaves one replacement
     * page mapped, exactly one frame must remain allocated over that baseline.
     */
    uintptr_t rollback_stats[15] = {0};
    check_probe("read exec rollback stats",
                redox_rt_test_read_exec_rollback_stats(rollback_stats, 15));

    const uintptr_t expected_magic = (uintptr_t)0x45585354UL;
    if (rollback_stats[0] != expected_magic)
        fail("rollback stats magic", EIO);
    if (rollback_stats[6] != 1 ||
        rollback_stats[7] != (uintptr_t)0x7ff00000UL ||
        rollback_stats[8] != 0 ||
        rollback_stats[9] != 0 ||
        rollback_stats[10] != 1 ||
        rollback_stats[11] == UINTPTR_MAX) {
        fprintf(stderr,
                "EXEC-STACK-ROLLBACK-REGRESSION: bad mapping stats "
                "present=%lu base=%#lx phys_contiguous_grant=%lu origin_matches=%lu "
                "overlaps=%lu frame=%#lx\n",
                (unsigned long)rollback_stats[6],
                (unsigned long)rollback_stats[7],
                (unsigned long)rollback_stats[8],
                (unsigned long)rollback_stats[9],
                (unsigned long)rollback_stats[10],
                (unsigned long)rollback_stats[11]);
        return EXIT_FAILURE;
    }

    /*
     * The replacement grant was transferred from the caller's address space,
     * so it was already included in the baseline. Stack removal must therefore
     * return both global counters exactly to that baseline, not free the
     * replacement frame a second time.
     */
    /*
     * Only the first page was replaced. The rollback must therefore release
     * the other 15 original exec-stack data frames while retaining the
     * replacement and its populated page-table path.
     */
    if (rollback_stats[12] != rollback_stats[3] ||
        rollback_stats[13] != rollback_stats[4] ||
        rollback_stats[12] + 15 != rollback_stats[1] ||
        rollback_stats[13] != rollback_stats[2] + 15 ||
        rollback_stats[14] != 16) {
        fprintf(stderr,
                "EXEC-STACK-ROLLBACK-REGRESSION: selective frame accounting mismatch "
                "free_before_cleanup=%lu free_after=%lu used_before_cleanup=%lu "
                "used_after=%lu overlaps_before=%lu\n",
                (unsigned long)rollback_stats[12],
                (unsigned long)rollback_stats[3],
                (unsigned long)rollback_stats[13],
                (unsigned long)rollback_stats[4],
                (unsigned long)rollback_stats[14]);
        return EXIT_FAILURE;
    }

    if (rollback_stats[5] < 2) {
        fprintf(stderr,
                "EXEC-STACK-ROLLBACK-REGRESSION: destination Arc references "
                "unexpectedly low: %lu\n",
                (unsigned long)rollback_stats[5]);
        return EXIT_FAILURE;
    }

    puts("EXEC-STACK-ROLLBACK-REGRESSION: grant ownership, frame accounting, and Arc lifetime passed");

    check_probe("remove replacement grant",
                redox_rt_test_unmap_exec_stack_replacement());
    check_probe("close retained destination address space",
                redox_rt_test_close_exec_destination_addrspace());

    status = pthread_barrier_destroy(&ready_barrier);
    if (status != 0)
        fail("pthread_barrier_destroy", status);

    /*
     * Exercise the independent partial-frame failpoint after the publication
     * race is completely cleaned up. It fails after one stack data frame has
     * been allocated, so the in-kernel prefix rollback must release it.
     */
    check_probe("arm partial stack-frame failpoint",
                redox_rt_test_fail_next_exec_stack_frame_after_one());
    errno = 0;
    execve("/bin/true", argv, envp);
    if (errno != ENOMEM)
        fail("execve partial-frame allocation failure", errno);

    puts("EXEC-STACK-ROLLBACK-REGRESSION: partial-frame rollback returned ENOMEM");

    /* The same destination must remain reusable after both independent failures. */
    execve("/bin/true", argv, envp);

    fail("retry exec unexpectedly returned", errno);
    return EXIT_FAILURE;
}

#else

int main(void) {
    /* The kernel probes and ABI exercised here are AArch32-only. */
    puts("exec-stack-rollback-race: skipped (not AArch32)");
    return EXIT_SUCCESS;
}

#endif
