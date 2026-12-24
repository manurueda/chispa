/* One small program with everything that the checker looks at. README.md says how it is built. */

#include <stdio.h>

#define KEEP __attribute__((noinline, used))

/* A symbol of its own, data that needs adjusting, and an import outside the GOT. */
static const char *const names[] = {"one", "two", "three"};
int (*const print)(const char *, ...) = printf;
int counter = 3;
int zeroed[64];
_Thread_local int per_thread = 5;

/* Another library may replace it, so it is looked up by name everywhere. */
__attribute__((weak)) int replaceable(int x) { return x + 1; }

/* External, but not for other libraries. */
KEEP __attribute__((visibility("hidden"))) int hidden(int x) { return x ^ counter; }

/* No frame at all. */
KEEP int add(int a, int b) { return a + b; }

KEEP static const char *name_of(int i) { return names[i % 3]; }

KEEP void hello(int i) { print("hello %s %d\n", name_of(i), ++zeroed[i]); }

/* Has to clean up when an exception goes through it: a personality and a table of its own. */
static void cleanup(int *x) { hello(*x); }
KEEP int guarded(int x) {
    __attribute__((cleanup(cleanup))) int local = x;
    hello(local);
    return replaceable(local) + per_thread;
}

/* Saves a register where the compact format cannot say, so its unwinding is in DWARF. */
int odd(int x);
__asm__(".globl _odd\n"
        ".p2align 2\n"
        "_odd:\n"
        ".cfi_startproc\n"
        "sub sp, sp, #64\n"
        ".cfi_def_cfa_offset 64\n"
        "stp x29, x30, [sp, #8]\n"
        ".cfi_offset w30, -48\n"
        ".cfi_offset w29, -56\n"
        "bl _hidden\n"
        "ldp x29, x30, [sp, #8]\n"
        "add sp, sp, #64\n"
        "ret\n"
        ".cfi_endproc\n");

/* What linkers put between a call and a function that is too far away. */
int far_add(int a, int b);
__asm__(".globl _far_add\n"
        ".p2align 2\n"
        "_far_add:\n"
        "adrp x16, _add@PAGE\n"
        "add x16, x16, _add@PAGEOFF\n"
        "br x16\n");

/* Numbers in the middle of code. The first would be a call to nowhere. */
int table(int i);
__asm__(".globl _table\n"
        ".p2align 2\n"
        "_table:\n"
        "adr x8, 1f\n"
        "ldr w0, [x8, w0, uxtw #2]\n"
        "ret\n"
        ".data_region jt32\n"
        "1: .long 0x95555555, 2, 3, 4\n"
        ".end_data_region\n");

int main(void) {
    int sum = guarded(1) + odd(2) + far_add(3, 4) + table(1);
    return sum == 17 ? 0 : sum;
}
