// this file is both C and CPP to check thread_local on C++ environment

#include <stdio.h>
#include <threads.h>


int global_var = 42;
thread_local int tls_var = 21;

#ifdef __cplusplus
volatile int tls_init_seed = 7;
volatile int tls_init_calls = 0;

int init_tls_val() {
    // Keep this as a per-thread runtime initializer, not a .tdata constant.
    ++tls_init_calls;
    return tls_init_seed;
}
thread_local int tls_var_dyn = init_tls_val();
#endif

#ifdef __cplusplus
extern "C" {
#endif /* __cplusplus */
void print()
{
    fprintf(stdout, "sharedlib: global_var == %d\n", global_var);
    fprintf(stdout, "sharedlib: tls_var == %d\n", tls_var);
#ifdef __cplusplus
    fprintf(stdout, "sharedlib: tls_var_dyn == %d\n", tls_var_dyn);
#endif
}

#ifdef __cplusplus
int get_tls_var_dyn()
{
    return tls_var_dyn;
}

int get_tls_init_count()
{
    return tls_init_calls;
}
#endif
#ifdef __cplusplus
}
#endif /* __cplusplus */
