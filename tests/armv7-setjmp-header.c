#include <setjmp.h>

#ifndef __ARM_PCS_VFP
#error "setjmp.h must use the AArch32 VFP procedure-call standard"
#endif

_Static_assert(sizeof(jmp_buf) == 160,
               "Cortex-A7 AAPCS32 jmp_buf must reserve 20 doublewords");
_Static_assert(sizeof(sigjmp_buf) == 160,
               "Cortex-A7 AAPCS32 sigjmp_buf must reserve 20 doublewords");
_Static_assert(_Alignof(jmp_buf) >= 8,
               "AAPCS32 jump buffers must be eight-byte aligned");

int armv7_setjmp_header_smoke(void)
{
    jmp_buf environment;
    sigjmp_buf signal_environment;
    return setjmp(environment) + sigsetjmp(signal_environment, 1);
}

void armv7_siglongjmp_header_smoke(sigjmp_buf environment)
{
    siglongjmp(environment, 1);
}
