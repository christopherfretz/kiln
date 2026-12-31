// [stmt.if]: at level 19 the default has its own context. The
// completeness assertion can wait until the definition of P.
//@ expect: compile-ok
//@ std: c++23
//@ requires: clang<22
//@ skip(clang): clang 19 checks the assertion at the earlier reference
struct P;
template<class T> constexpr void bad() { static_assert(sizeof(T) > 0); }
template<class T> void run(void (*p)() = &bad<T>);
void f() { if constexpr (false) run<P>(); }
struct P {};
