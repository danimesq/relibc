.syntax unified
.fpu vfpv4

.global _longjmp
.global longjmp
.type _longjmp,%function
.type longjmp,%function

_longjmp:
longjmp:
	mov ip,r0
	movs r0,r1
	moveq r0,#1
	ldmia ip!,{{v1,v2,v3,v4,v5,v6,sl,fp}}
	ldmia ip!,{{r2,lr}}
	mov sp,r2

	// Restore the AAPCS32 callee-saved VFP register bank saved by setjmp.
	vldmia ip!,{{d8-d11}}
	// Skip the signal-mask slot at jmp_buf[9].
	add ip,ip,#8
	vldmia ip!,{{d12-d15}}
	bx lr
