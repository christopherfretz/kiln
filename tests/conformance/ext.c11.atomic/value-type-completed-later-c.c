// C11 6.7.2.4: `_Atomic(T)` may name an incomplete `T`. A constant
// expression that names a pointer to the atomic type before `T` is complete
// does not fix its size: afterwards it is that of the complete type.
//@ std: c17
//@ expect: compile-ok
//@ skip(clang): clang rejects `_Atomic` over an incomplete type; GCC accepts it
struct S;
struct Holder { _Atomic(struct S) *p; int n; };
enum { null = (_Atomic(struct S) *)0 == 0, size = sizeof(struct Holder) };
struct S { int a, b; };
_Static_assert(sizeof(_Atomic(struct S)) == 8, "");
_Static_assert(sizeof(_Atomic(struct S)[3]) == 24, "");
_Static_assert(sizeof(*((struct Holder *)0)->p) == 8, "");
