#define _GNU_SOURCE

/*
 * Deterministic regression for the ARMv7 exec-stack publication/rollback race.
 *
 * The main thread is the exec writer. A real sibling pthread waits at the
 * kernel's post-map/pre-publication rendezvous, unmaps the just-created stack
 * range, installs a replacement grant at the first page, and releases the
 * writer. The forced publication failure then drives the production rollback.
 *
 * Acceptance: the replacement mapping must still occupy STACK_BASE after
 * rollback. The test removes that page and retries exec; the retry must succeed.
 */
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

extern unsigned long getauxval(unsigned long type);
extern unsigned long redox_rt_test_open_exec_destination_addrspace(void);

#if defined(__arm__)

#define AT_REDOX_THR_FD 42UL

#define STACK_TOP ((uintptr_t)0x80000000UL)
#define STACK_SIZE ((size_t)0x00100000UL)
#define STACK_BASE (STACK_TOP - STACK_SIZE)
#define PAGE_SIZE_REDOX ((size_t)4096)

#define ADDRSPACE_OP_MMAP ((uintptr_t)0)
#define ADDRSPACE_OP_MUNMAP ((uintptr_t)1)
#define ADDRSPACE_ANON_FD UINTPTR_MAX

/* Values from redox_syscall::flag::MapFlags. */
#define REDOX_PROT_WRITE ((uintptr_t)0x00020000)
#define REDOX_PROT_READ ((uintptr_t)0x00040000)
#define REDOX_MAP_FIXED_NOREPLACE ((uintptr_t)0x0000000c)

static int thread_fd = -1;
static uintptr_t addrspace_fd = UINTPTR_MAX;
static pthread_barrier_t ready_barrier;
static int worker_status = 0;

static void fail(const char *operation, int error) {
    fprintf(stderr, "exec-stack-rollback-race: %s failed: errno=%d\n",
            operation, error);
    _exit(EXIT_FAILURE);
}

static int open_probe(const char *name) {
    int fd = openat(thread_fd, name, O_RDONLY);
    if (fd < 0)
        fail(name, errno);
    return fd;
}

static void close_probe(const char *name) {
    int fd = open_probe(name);
    if (close(fd) != 0)
        fail("close probe handle", errno);
}

static ssize_t remote_unmap(uintptr_t base, size_t length) {
    uintptr_t request[3] = {
        ADDRSPACE_OP_MUNMAP,
        base,
        (uintptr_t)length,
    };
    return write((int)addrspace_fd, request, sizeof(request));
}

static ssize_t remote_map_noreplace(uintptr_t base, size_t length) {
    uintptr_t request[6] = {
        ADDRSPACE_OP_MMAP,
        ADDRSPACE_ANON_FD,
        0,
        base,
        (uintptr_t)length,
        REDOX_PROT_READ | REDOX_PROT_WRITE | REDOX_MAP_FIXED_NOREPLACE,
    };
    return write(addrspace_fd, request, sizeof(request));
}

static void *replacement_worker(void *unused) {
    (void)unused;

    int barrier_status = pthread_barrier_wait(&ready_barrier);
    if (barrier_status != 0 && barrier_status != PTHREAD_BARRIER_SERIAL_THREAD) {
        worker_status = barrier_status;
        return NULL;
    }

    /*
     * This Proc endpoint cooperatively yields until the exec writer reaches
     * the exact boundary after map_exec_stack released the address-space lock.
     */
    int wait_fd = open_probe("test-wait-exec-publish-pause");
    if (close(wait_fd) != 0) {
        worker_status = errno;
        (void)open_probe("test-release-exec-publish-pause");
        return NULL;
    }

    /* Exercise the normal remote AddrSpace write ABI, not a test-only mapper. */
    ssize_t unmapped = remote_unmap(STACK_BASE, STACK_SIZE);
    if (unmapped != (ssize_t)(3 * sizeof(uintptr_t))) {
        worker_status = unmapped < 0 ? errno : EIO;
        close_probe("test-release-exec-publish-pause");
        return NULL;
    }

    /*
     * Install only the first page as a deliberately different grant. A
     * successful mmap result is the requested remote virtual address.
     */
    ssize_t mapped = remote_map_noreplace(STACK_BASE, PAGE_SIZE_REDOX);
    if (mapped != (ssize_t)STACK_BASE) {
        worker_status = mapped < 0 ? errno : EIO;
        close_probe("test-release-exec-publish-pause");
        return NULL;
    }

    close_probe("test-release-exec-publish-pause");
    return NULL;
}

int main(void) {
    thread_fd = (int)getauxval(AT_REDOX_THR_FD);
    if (thread_fd < 0)
        fail("getauxval(AT_REDOX_THR_FD)", ENOENT);

    /*
     * This non-CLOEXEC handle addresses the exec writer's own address space.
     * The descriptor table is shared with its pthread sibling.
     */
    /*
     * Ask redox-rt for the same kind of fresh destination address space that
     * fexec_impl creates for this process's exec request. A plain "addrspace"
     * handle would point at the caller's current mapping and test the wrong
     * address space.
     */
    addrspace_fd = redox_rt_test_open_exec_destination_addrspace();
    if (addrspace_fd == UINTPTR_MAX)
        fail("redox_rt_test_open_exec_destination_addrspace", errno);

    close_probe("test-arm-exec-publish-pause");
    close_probe("test-fail-exec-publish");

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
     * MAP_FIXED_NOREPLACE is the ownership assertion. EEXIST means the page
     * installed by the sibling survived the failed exec's rollback.
     */
    errno = 0;
    ssize_t collision = remote_map_noreplace(STACK_BASE, PAGE_SIZE_REDOX);
    if (collision >= 0) {
        (void)remote_unmap(STACK_BASE, PAGE_SIZE_REDOX);
        fprintf(stderr,
                "EXEC-STACK-ROLLBACK-REGRESSION: replacement grant was removed "
                "by rollback; remap returned %#lx\n",
                (unsigned long)collision);
        return EXIT_FAILURE;
    }
    if (errno != EEXIST)
        fail("verify replacement grant", errno);

    puts("EXEC-STACK-ROLLBACK-REGRESSION: replacement grant preserved");

    /* Clear the replacement, then prove the same process can retry exec. */
    ssize_t removed = remote_unmap(STACK_BASE, PAGE_SIZE_REDOX);
    if (removed != (ssize_t)(3 * sizeof(uintptr_t)))
        fail("remove replacement before retry", removed < 0 ? errno : EIO);

    status = pthread_barrier_destroy(&ready_barrier);
    if (status != 0)
        fail("pthread_barrier_destroy", status);

    close((int)addrspace_fd);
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
