.syntax unified
.fpu vfpv4

.global __setjmp
.global _setjmp
.global setjmp
.type __setjmp,%function
.type _setjmp,%function
.type setjmp,%function

__setjmp:
_setjmp:
setjmp:
	mov ip,r0
	stmia ip!,{{v1,v2,v3,v4,v5,v6,sl,fp}}
	mov r2,sp
	stmia ip!,{{r2,lr}}
	mov r0,#0

	// The Redox ARMv7 target is built for the VFPv4 hard-float ABI.
	// d8-d15 are callee-saved under AAPCS32 and must survive longjmp.
	vstmia ip!,{{d8-d11}}
	// __sigsetjmp_tail stores the 64-bit signal mask at jmp_buf[9].
	add ip,ip,#8
	vstmia ip!,{{d12-d15}}
	bx lr
