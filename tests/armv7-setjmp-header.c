#include <setjmp.h>

#ifndef __ARM_PCS_VFP
#error "setjmp.h must use the AArch32 VFP procedure-call standard"
#endif

_Static_assert(sizeof(jmp_buf) == 160,
               "AArch32 CLIBABI jmp_buf must reserve 20 doublewords");
_Static_assert(_Alignof(jmp_buf) >= 8,
               "AAPCS32 jmp_buf must be eight-byte aligned");

int armv7_setjmp_header_smoke(void)
{
    jmp_buf environment;
    return setjmp(environment);
}
