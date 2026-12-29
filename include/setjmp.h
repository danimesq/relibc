#ifndef _SETJMP_H
#define _SETJMP_H

#ifdef __aarch64__
typedef unsigned long long jmp_buf[22];
#endif

#ifdef __arm__
/*
 * Use the AArch32 CLIBABI maximum minimum: 20 aligned doublewords (160 bytes).
 * This accommodates the legacy ARM dispatch path's optional co-processor
 * state as well as the Redox Cortex-A7 path, which saves r4-r11, SP/LR and
 * VFP d8-d15. The public buffer remains suitably aligned for VFP transfers.
 */
typedef unsigned long long jmp_buf[20];
#endif

#ifdef __i386__
typedef unsigned long long jmp_buf[6];
#endif

#ifdef __x86_64__
typedef unsigned long long jmp_buf[16];
#endif

#ifdef __riscv
typedef unsigned long long jmp_buf[26];
#endif

typedef jmp_buf sigjmp_buf;

#ifdef __cplusplus
extern "C" {
#endif

int setjmp(jmp_buf buf);
void longjmp(jmp_buf buf, int value);
int sigsetjmp(jmp_buf buf, int savemask);
void siglongjmp(sigjmp_buf buf, int value);

#ifdef __cplusplus
} // extern "C"
#endif

#endif /* _SETJMP_H */
