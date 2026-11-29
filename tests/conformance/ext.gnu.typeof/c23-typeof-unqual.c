// C23 6.7.3.6 (typeof_unqual): strips every top-level qualifier in C23
// mode — cv, restrict, _Atomic, and address spaces — for both type and
// expression operands, keeping qualifiers on a pointer's pointee and
// matching clang 19's array element behavior.
// Probe: clang-19 -std=c23 -fsyntax-only accepts this file silently.
//@ expect: compile-ok
//@ args: -std=c23
//@ strict-diags
_Static_assert(_Generic((typeof_unqual(_Atomic int)*)0, int*: 1, default: 2) == 1, "_Atomic int");
_Static_assert(_Generic((typeof_unqual(const volatile _Atomic int)*)0, int*: 1, default: 2) == 1, "cv _Atomic int");
_Static_assert(_Generic((typeof_unqual(__attribute__((address_space(1))) int)*)0, int*: 1, default: 2) == 1, "address_space(1) int");
_Static_assert(_Generic((typeof_unqual(const __attribute__((address_space(1))) _Atomic int)*)0, int*: 1, default: 2) == 1, "const as1 _Atomic int");
_Static_assert(_Generic((typeof_unqual(__attribute__((address_space(1))) int *)*)0, __attribute__((address_space(1))) int **: 1, default: 2) == 1, "pointee address space kept");
_Static_assert(_Generic((typeof_unqual(__attribute__((address_space(1))) int * const restrict)*)0, __attribute__((address_space(1))) int **: 1, default: 2) == 1, "top-level const restrict stripped");
_Static_assert(_Generic((typeof_unqual(const _Atomic int[3])*)0, _Atomic(int)(*)[3]: 1, default: 2) == 1, "array of const _Atomic int");
_Static_assert(_Generic((typeof_unqual(const __attribute__((address_space(1))) int[3])*)0, int(*)[3]: 1, default: 2) == 1, "array of const as1 int");

_Atomic int ai = 0;
const volatile _Atomic int cvai = 0;
__attribute__((address_space(1))) int asi = 0;
const _Atomic int ca[3] = {0};
const __attribute__((address_space(1))) int casa[3] = {0};
__attribute__((address_space(1))) int * const cp = 0;

_Static_assert(_Generic((typeof_unqual(ai)*)0, int*: 1, default: 2) == 1, "expr _Atomic");
_Static_assert(_Generic((typeof_unqual(cvai)*)0, int*: 1, default: 2) == 1, "expr cv _Atomic");
_Static_assert(_Generic((typeof_unqual(asi)*)0, int*: 1, default: 2) == 1, "expr as1");
_Static_assert(_Generic((typeof_unqual(ca)*)0, _Atomic(int)(*)[3]: 1, default: 2) == 1, "expr array const _Atomic");
_Static_assert(_Generic((typeof_unqual(casa)*)0, int(*)[3]: 1, default: 2) == 1, "expr array const as1");
_Static_assert(_Generic((typeof_unqual(cp)*)0, __attribute__((address_space(1))) int **: 1, default: 2) == 1, "expr pointee as1");
