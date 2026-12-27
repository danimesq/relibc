.syntax unified
.fpu vfpv4

.global sigsetjmp
.global __sigsetjmp
.type sigsetjmp,%function
.type __sigsetjmp,%function

sigsetjmp:
__sigsetjmp:
	cmp r1,#0
	beq 1f

	// Reserve two words after the setjmp frame for this wrapper's LR and r4.
	// The setjmp frame ends at byte 112; jmp_buf provides 120 bytes.
	str lr,[r0,#112]
	str r4,[r0,#116]
	mov r4,r0
	bl setjmp

	// __sigsetjmp_tail saves/restores the signal mask at jmp_buf[9].
	mov r1,r0
	mov r0,r4
	ldr lr,[r0,#112]
	ldr r4,[r0,#116]
.hidden __sigsetjmp_tail
	b __sigsetjmp_tail

1:
	b setjmp
