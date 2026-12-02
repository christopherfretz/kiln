// [over.match.class.deduct]/1, [over.match.copy]/1.1,
// [over.match.funcs.general]/8 (WP-3861): with no other guide, the
// deduction itself fails: the guide whose explicit-specifier evaluates to
// true is not a candidate of copy-initialization.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang 19 and 22 deduce H<int> from the explicit guide, then report "no viable conversion from 'void (*)(int)' to 'H<int>'"
//@ diag: 16:3 error "no viable constructor or deduction guide for deduction of template arguments of 'H'"
//@ diag: 14:27 note "candidate template ignored: could not match 'H<T>' against 'void (*)(int)'"
//@ diag: 14:27 note "implicit deduction guide declared as 'template <class T> H(H<T>) -> H<T>'"
//@ diag: 14:81 note "explicit constructor is not a candidate (explicit specifier evaluates to true)"
//@ diag: 14:81 note "implicit deduction guide declared as 'template <class T, class U> explicit(__is_void(U) && true) H(U (*)(T)) -> H<T>'"
template <class T> struct H { template <class U> explicit(__is_void(U) && true) H(U (*)(T)) {} };
void fn(int);
H h = &fn;
