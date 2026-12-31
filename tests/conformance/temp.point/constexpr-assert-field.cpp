// [temp.inst]/5: an initializer fold can need the body before P is complete.
//@ expect: compile-fail
//@ std: c++23
//@ diag: 6 error "invalid application of 'sizeof' to an incomplete type"
struct P;
template<class T> constexpr void f(T*) { static_assert(sizeof(T) > 0); }
struct S { int m = (f<P>(nullptr), 1); };
S s;
struct P {};
