#ifdef __APPLE__
#define NAME _add_in_assembly
#else
#define NAME add_in_assembly
    .section .note.GNU-stack,"",%progbits
#endif
    .text
    .p2align 2
    .globl NAME
NAME:
#ifdef __aarch64__
    add x0, x0, x1
#else
    lea (%rdi,%rsi), %rax
#endif
    ret
