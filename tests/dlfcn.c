#include <assert.h>
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <threads.h>

#define SHARED_LIB "sharedlib.so"
#define SHARED_LIB_CPP "sharedlib_cpp.so"

int add(int a, int b) { return a + b; }

// Exported initial-exec TLS symbols exercise the executable's startup DTV.
_Thread_local int main_tls_bss = 0;
_Thread_local int main_tls_data = 31;

void test_dlopen_null(int rtld) {
    void *handle = dlopen(NULL, rtld);
    if (!handle) {
        printf("dlopen(NULL) failed: %s\n", dlerror());
        exit(1);
    }

    int (*f)(int, int);
    *(void **)(&f) = dlsym(handle, "add");

    if (!f) {
        printf("dlsym(handle, add) failed: %s\n", dlerror());
        exit(2);
    }
    int a = 22;
    int b = 33;
    printf("add(%d, %d) = %d\n", a, b, f(a, b));
    dlclose(handle);
}

void test_dlopen_libc(int rtld) {
    void *handle = dlopen("libc.so.6", rtld);
    if (!handle) {
        printf("dlopen(libc.so.6) failed\n");
        exit(1);
    }

    int (*f)(const char *);
    *(void **)(&f) = dlsym(handle, "puts");

    if (!f) {
        printf("dlsym(handle, puts) failed\n");
        exit(2);
    }
    f("puts from dlopened libc");
    dlclose(handle);
}

void test_dlsym_function(char *lib, int rtld) {
    void *handle = dlopen(lib, rtld);
    if (!handle) {
        printf("dlopen(%s) failed: %s\n", lib, dlerror());
        exit(1);
    }

    void (*f)();
    *(void **)(&f) = dlsym(handle, "print");

    if (!f) {
        printf("dlsym(handle, print) failed\n");
        exit(2);
    }
    f();
    dlclose(handle);
}

struct tls_function_state {
    void *handle;
    const char *symbol;
    int result;
};

int call_tls_function_in_thread(void *argument) {
    struct tls_function_state *state = argument;
    int (*function)(void);
    *(void **)(&function) = dlsym(state->handle, state->symbol);
    if (!function) {
        return 1;
    }

    state->result = function();
    return 0;
}

void test_dlsym_tls_function(char *lib, const char *symbol, int rtld, int expected) {
    void *handle = dlopen(lib, rtld);
    if (!handle) {
        printf("dlopen(%s) for TLS function failed: %s\\n", lib, dlerror());
        exit(1);
    }

    struct tls_function_state state = {
        .handle = handle,
        .symbol = symbol,
        .result = -1,
    };
    thrd_t thread;
    if (thrd_create(&thread, call_tls_function_in_thread, &state) != thrd_success) {
        printf("thrd_create for TLS function %s failed\\n", symbol);
        exit(3);
    }

    int thread_result = -1;
    if (thrd_join(thread, &thread_result) != thrd_success || thread_result != 0 ||
        state.result != expected) {
        printf("TLS function %s returned %d, expected %d\\n",
               symbol, state.result, expected);
        exit(4);
    }

    printf("worker: %s == %d\\n", symbol, state.result);
    dlclose(handle);
}

void test_dlsym_global_var(char *lib, int rtld) {
    void *handle = dlopen(lib, rtld);
    if (!handle) {
        printf("dlopen(%s) failed: %s\n", lib, dlerror());
        exit(1);
    }
    int *global_var = dlsym(handle, "global_var");
    if (!global_var) {
        printf("dlsym(handle, global_var) failed\n");
        exit(2);
    }
    printf("main: global_var == %d\n", *global_var);
    dlclose(handle);
}

struct tls_thread_state {
    void *handle;
    const char *symbol;
    int initial_value;
    int updated_value;
    int worker_value;
    int *address;
};

int read_and_update_tls_in_thread(void *argument) {
    struct tls_thread_state *state = argument;
    int *tls_var = dlsym(state->handle, state->symbol);
    if (!tls_var) {
        return 1;
    }

    state->address = tls_var;
    state->initial_value = *tls_var;
    *tls_var = state->worker_value;
    state->updated_value = *tls_var;
    return 0;
}

void verify_tls_isolation(
    void *handle,
    const char *symbol,
    int initial_value,
    int main_value,
    int worker_value
) {
    int *tls_var = dlsym(handle, symbol);
    if (!tls_var) {
        printf("dlsym(handle, %s) failed: %s\n", symbol, dlerror());
        exit(2);
    }

    printf("main: %s == %d\n", symbol, *tls_var);
    *tls_var = main_value;

    struct tls_thread_state state = {
        .handle = handle,
        .symbol = symbol,
        .initial_value = -1,
        .updated_value = -1,
        .worker_value = worker_value,
        .address = NULL,
    };
    thrd_t thread;
    if (thrd_create(&thread, read_and_update_tls_in_thread, &state) != thrd_success) {
        printf("thrd_create for TLS probe %s failed\n", symbol);
        exit(3);
    }

    int thread_result = -1;
    if (thrd_join(thread, &thread_result) != thrd_success || thread_result != 0) {
        printf("TLS worker for %s failed\n", symbol);
        exit(4);
    }

    if (state.address == tls_var || state.initial_value != initial_value ||
        state.updated_value != worker_value || *tls_var != main_value) {
        printf("TLS isolation failed for %s: main=%d worker=%d->%d\n",
               symbol, *tls_var, state.initial_value, state.updated_value);
        exit(5);
    }

    printf("main: %s after worker == %d\n", symbol, *tls_var);
    printf("worker: %s == %d -> %d\n",
           symbol, state.initial_value, state.updated_value);

    // Keep the RTLD_LAZY and RTLD_NOW passes independent in this process.
    *tls_var = initial_value;
}

void test_dlsym_initial_tls(int rtld) {
    void *handle = dlopen(NULL, rtld);
    if (!handle) {
        printf("dlopen(NULL) for initial TLS failed: %s\n", dlerror());
        exit(1);
    }

    // Both symbols belong to the main executable's initial PT_TLS module.
    // The first is zero-filled (.tbss); the second has an initialized image.
    verify_tls_isolation(handle, "main_tls_bss", 0, 4, 100);
    verify_tls_isolation(handle, "main_tls_data", 31, 32, 101);
    dlclose(handle);
}

void test_dlsym_tls_var(char *lib, int rtld) {
    void *handle = dlopen(lib, rtld);
    if (!handle) {
        printf("dlopen(%s) failed: %s\n", lib, dlerror());
        exit(1);
    }

    // This module is added after startup and must be allocated lazily for
    // each thread the first time __tls_get_addr resolves it.
    verify_tls_isolation(handle, "tls_var", 21, 22, 99);
    dlclose(handle);
}

void test_dladdr_function(char *lib, int rtld) {
    void *handle = dlopen(lib, rtld);
    if (!handle) {
        printf("dlopen(%s) failed: %s\n", lib, dlerror());
        exit(1);
    }

    void (*f)();
    *(void **)(&f) = dlsym(handle, "print");

    if (!f) {
        printf("dlsym(handle, print) failed\n");
        exit(2);
    }

    Dl_info info;
    if (dladdr((void *)(uintptr_t)f, &info) != 0) {
        printf("main: (%s, %s)\n", strrchr(info.dli_fname, '/') + 1, info.dli_sname);
    } else {
        printf("dladdr(print) failed: %s\n", dlerror());
    }

    dlclose(handle);
}

void test_dlunload(char *lib, int rtld) {
    void *handle = dlopen(lib, rtld | RTLD_LOCAL);
    void *handle2 = dlopen(lib, rtld | RTLD_LOCAL);
    assert(handle == handle2 && handle);
    assert(!dlclose(handle));
    void *handle3 = dlopen(lib, rtld | RTLD_GLOBAL);
    assert(handle3);
    assert(!dlclose(handle3));
    if (rtld == RTLD_NOW) return; // unimplemented
    void *handle4 = dlopen(lib, rtld | RTLD_NOLOAD);
    assert(handle4 == handle3);
    assert(!dlclose(handle4));
    assert(!dlclose(handle3));
    void *handle5 = dlopen(lib, rtld | RTLD_NOLOAD);
    assert(handle5 == NULL);
    void *handle6 = dlopen(lib, rtld | RTLD_NOLOAD);
    assert(handle6 == NULL);
}

void test(int rtld) {
    test_dlopen_null(rtld);
    test_dlsym_initial_tls(rtld);
    test_dlopen_libc(rtld);
    printf("--sharedlib.so--\n");
    test_dlsym_function(SHARED_LIB, rtld);
    test_dlsym_global_var(SHARED_LIB, rtld);
    test_dlsym_tls_var(SHARED_LIB, rtld);
    test_dladdr_function(SHARED_LIB, rtld);
    test_dlunload(SHARED_LIB, rtld);
    printf("--sharedlib_cpp.so--\n");
    test_dlsym_function(SHARED_LIB_CPP, rtld);
    test_dlsym_tls_function(SHARED_LIB_CPP, "get_tls_var_dyn", rtld, 7);
    test_dlsym_global_var(SHARED_LIB_CPP, rtld);
    test_dlsym_tls_var(SHARED_LIB_CPP, rtld);
    test_dladdr_function(SHARED_LIB_CPP, rtld);
    test_dlunload(SHARED_LIB_CPP, rtld);
}

int main() {
    printf("--RTLD_LAZY--\n");
    test(RTLD_LAZY);
    printf("--RTLD_NOW--\n");
    test(RTLD_NOW);
}

