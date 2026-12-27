#ifndef _SETJMP_H
#define _SETJMP_H

#ifdef __aarch64__
typedef unsigned long long jmp_buf[22];
#endif

#ifdef __arm__
#ifndef __ARM_PCS_VFP
#error "The Redox AArch32 target requires the VFP procedure-call standard"
#endif
/*
 * AAPCS32 requires space for r4-r11, SP/LR and d8-d15 when VFP is part of
 * the procedure-call standard. Cortex-A7 has no WMMX state, so 15 aligned
 * doublewords (120 bytes) satisfy the AArch32 ABI minimum.
 */
typedef unsigned long long jmp_buf[15];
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
int siglongjmp(jmp_buf buf, int savemask);

#ifdef __cplusplus
} // extern "C"
#endif

#endif /* _SETJMP_H */
