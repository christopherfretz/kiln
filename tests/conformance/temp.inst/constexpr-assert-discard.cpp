// [temp.inst]/8: a discarded default argument must keep its diagnostic.
//@ expect: compile-fail
//@ std: c++23
//@ requires: clang>=22
//@ diag: 7:56 error "invalid application of 'sizeof' to an incomplete type 'P'"
struct P;
template<class T> constexpr void bad() { static_assert(sizeof(T) > 0); }
template<class T> void run(void (*p)() = &bad<T>);
void f() { if constexpr (false) run<P>(); }
struct P {};
