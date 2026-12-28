// [intro.execution]/6, [basic.def.odr]/2, [temp.inst]/5: a default argument is
// written outside the call that uses it, so in a lambda-expression in a noexcept
// operand it is potentially evaluated, and the constexpr function it names is
// instantiated. clang 19 and 22 agree. g++ accepts: GCC 13 and 14 report neither
// of these, GCC 16.1 only the first (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ skip(gcc): g++ 13 and 14 accept
//@ diag: 13:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 14:36 note "in instantiation of function template specialization 'f<int, 1>' requested here"
//@ diag: 13:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 15:64 note "in instantiation of function template specialization 'f<int, 2>' requested here"
template<class T, int N> constexpr int f() { return T::none; }
bool outside = noexcept([](int x = f<int, 1>()) { return x; }() == 1);
template<class T> void inside() { bool b = noexcept([](int x = f<int, 2>()) { return x; }() == 1); }
template void inside<int>();
