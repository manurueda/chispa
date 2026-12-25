    .text
    .globl add_in_assembly
add_in_assembly:
    lea (%rdi,%rsi), %rax
    ret
    .section .note.GNU-stack,"",%progbits
