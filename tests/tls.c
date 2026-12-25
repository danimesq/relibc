#include <stdio.h>
#include <threads.h>

_Thread_local int tbss = 0;
_Thread_local int tdata = 1;

static int read_tls_from_worker(void *argument) {
    (void)argument;

    printf("worker: %d == 0\n", tbss);
    printf("worker: %d == 1\n", tdata);

    tbss = 2;
    tdata = 3;
    return 0;
}

int main(void) {
    printf("%d == 0\n", tbss);
    printf("%d == 1\n", tdata);

    thrd_t worker;
    if (thrd_create(&worker, read_tls_from_worker, NULL) != thrd_success) {
        return 1;
    }

    int worker_result = -1;
    if (thrd_join(worker, &worker_result) != thrd_success || worker_result != 0) {
        return 2;
    }

    // Writes made by the worker must not modify the initial thread's TLS.
    printf("main: %d == 0\n", tbss);
    printf("main: %d == 1\n", tdata);
    return 0;
}
