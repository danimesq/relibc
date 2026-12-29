#![no_std]
#![feature(linkage)]
#![deny(unsafe_op_in_unsafe_fn)]

use core::arch::global_asm;

#[cfg(target_arch = "arm")]
global_asm!(
    r#"
    .syntax unified
    .arm

    .weak _DYNAMIC
    .hidden _DYNAMIC

    .section .text._start, "ax", %progbits
    .balign 4
    .globl _start
    .type _start, %function
_start:
    // Preserve the process's initial stack and satisfy the AAPCS32 call ABI.
    mov r4, sp
    bic sp, sp, #7

    // relibc_ld_so_start(stack=r0, ld_entry=r1, dynamic=r2).
    mov r0, r4
    adr r1, _start
    // Load a link-time PC-relative displacement to _DYNAMIC.
    adr r2, .Ldynamic_delta
    ldr r3, [r2]
    add r2, r2, r3
    b .Lcall_ld_so_start
    .balign 4
.Ldynamic_delta:
    .word _DYNAMIC - .Ldynamic_delta
.Lcall_ld_so_start:
    bl relibc_ld_so_start

    // Restore the original stack and leave only the new entry address in r0.
    mov sp, r4
    mov r1, #0
    mov r2, #0
    mov r3, #0
    mov r4, #0
    mov r5, #0
    mov r6, #0
    mov r7, #0
    mov r8, #0
    mov r9, #0
    mov r10, #0
    mov r11, #0
    mov r12, #0
    mov lr, #0
    bx r0
    udf #0
    .size _start, . - _start
    "#
);

#[cfg(target_arch = "aarch64")]
global_asm!(
    "
.weak _DYNAMIC
.hidden _DYNAMIC

.global _start
_start:
    mov x28, sp
    // align stack to 16 bytes
    and sp, x28, #0xfffffffffffffff0
    adr x1, _start
    mov x0, x28
    adrp x2, _DYNAMIC
    add x2, x2, #:lo12:_DYNAMIC
    // ld_so_start(stack=x0, ld_entry=x1, dynamic=x2)
    bl relibc_ld_so_start
    // restore original stack, clear registers, and jump to the new start function
    mov sp, x28
    mov x1, xzr
    mov x2, xzr
    mov x3, xzr
    mov x4, xzr
    mov x5, xzr
    mov x6, xzr
    mov x7, xzr
    mov x8, xzr
    mov x9, xzr
    mov x10, xzr
    mov x11, xzr
    mov x12, xzr
    mov x13, xzr
    mov x14, xzr
    mov x15, xzr
    mov x16, xzr
    mov x17, xzr
    mov x18, xzr
    mov x19, xzr
    mov x20, xzr
    mov x21, xzr
    mov x22, xzr
    mov x23, xzr
    mov x24, xzr
    mov x25, xzr
    mov x26, xzr
    mov x27, xzr
    mov x28, xzr
    mov x29, xzr
    mov x30, xzr
    br x0
    udf #0
"
);

#[cfg(target_arch = "x86")]
global_asm!(
    "
.globl _start
_start:
    push esp
    call relibc_ld_so_start
    pop esp

    # Restore original stack, clear registers, and jump to new start function
    xor ecx, ecx
    xor edx, edx
    xor ebx, ebx
    xor ebp, ebp
    xor esi, esi
    xor edi, edi
    fninit
    jmp eax
    ud2
"
);

#[cfg(target_arch = "x86_64")]
global_asm!(
    "
.weak _DYNAMIC
.hidden _DYNAMIC

.globl _start
_start:
    lea rsi, [rip + _start]

    # Save original stack and align stack to 16 bytes
    mov rbp, rsp
    and rsp, 0xfffffffffffffff0

    # Call ld_so_start(stack=rdi, ld_entry=rsi, dynamic=rdx)
    mov rdi, rbp
    lea rdx, [rip + _DYNAMIC]
    call relibc_ld_so_start

    # Restore original stack, clear registers, and jump to new start function
    mov rsp, rbp
    xor rcx, rcx
    xor rdx, rdx
    xor rdi, rdi
    xor rsi, rsi
    xor r8, r8
    xor r9, r9
    xor r10, r10
    xor r11, r11
    fninit
    jmp rax
    ud2
"
);

#[cfg(target_arch = "riscv64")]
global_asm!(
    "
.weak _DYNAMIC
.hidden _DYNAMIC

.globl _start
_start:
    # Save original stack and align stack to 16 bytes
    mv s0, sp
    andi sp, sp, -16

    # Call ld_so_start(stack=a0, ld_entry=a1, dynamic=a2)
    mv a0, s0
    lla a1, _start
    lla a2, _DYNAMIC
    call relibc_ld_so_start

    # Restore original stack, clear registers, and jump to new start function
    mv sp, s0
    mv t0, a0
    li ra, 0
    li t1, 0
    li t2, 0
    li s0, 0
    li s1, 0
    li a0, 0
    li a1, 0
    li a2, 0
    li a3, 0
    li a4, 0
    li a5, 0
    li a6, 0
    li a7, 0
    li s2, 0
    li s3, 0
    li s4, 0
    li s5, 0
    li s6, 0
    li s7, 0
    li s8, 0
    li s9, 0
    li s10, 0
    li s11, 0
    li t3, 0
    li t4, 0
    li t5, 0
    li t6, 0
    jr t0
    unimp
"
);

#[unsafe(no_mangle)]
pub unsafe extern "C" fn main(_argc: isize, _argv: *const *const i8) -> usize {
    // LD
    0x1D
}

#[linkage = "weak"]
#[unsafe(no_mangle)]
extern "C" fn relibc_panic(_pi: &::core::panic::PanicInfo) -> ! {
    loop {}
}

#[panic_handler]
#[linkage = "weak"]
pub unsafe fn rust_begin_unwind(pi: &::core::panic::PanicInfo) -> ! {
    relibc_panic(pi)
}
