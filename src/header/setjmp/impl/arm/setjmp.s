.syntax unified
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

	/*
	 * armv7-unknown-redox is pinned to Cortex-A7 with the AArch32 hard-float
	 * ABI. VFP is part of this target contract, so preserve d8-d15 every time.
	 * This removes musl's Linux dynamic-linker-only __hwcap dependency.
	 */
	.fpu vfpv4
	vstmia ip!,{{d8-d15}}

	mov r0,#0
	bx lr
