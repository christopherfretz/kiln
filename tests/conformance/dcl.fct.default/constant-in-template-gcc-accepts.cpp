// [expr.const]/21, [temp.inst]/5: a default argument that a constant-expression
// of a template definition uses is needed for constant evaluation, so the
// constexpr function it names is instantiated although the template is not. Such a
// program is ill-formed with no diagnostic required ([temp.res.general]/6);
// kiln reports it, as clang 19 and 22 do. g++ accepts: GCC 13, 14 and 16.1
// report none of these (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(gcc): g++ 13, 14 and 16.1 accept
//@ diag: 23:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 25:63 note "in instantiation of function template specialization 'f<int, 1>' requested here"
//@ diag: 23:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 26:63 note "in instantiation of function template specialization 'f<int, 2>' requested here"
//@ diag: 23:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 27:61 note "in instantiation of function template specialization 'f<int, 3>' requested here"
//@ diag: 23:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 28:61 note "in instantiation of function template specialization 'f<int, 4>' requested here"
//@ diag: 23:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 29:67 note "in instantiation of function template specialization 'f<int, 5>' requested here"
//@ diag: 23:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 30:70 note "in instantiation of function template specialization 'f<int, 6>' requested here"
template<class T, int N> constexpr int f() { return T::none; }
template<bool> struct B {};
template<class T> void assertion() { static_assert([](int x = f<int, 1>()) { return x; }() == 1); }
template<class T> void condition() { if constexpr ([](int x = f<int, 2>()) { return x; }() == 1) {} }
template<class T> void argument() { using A = B<([](int x = f<int, 3>()) { return x; }() == 1)>; }
template<class T> void enumerator() { enum { e = [](int x = f<int, 4>()) { return x; }() }; }
template<class T> void specifier() { void g() noexcept([](int x = f<int, 5>()) { return x; }() == 1); }
template<class T> void instantiated() { void g() noexcept([](int x = f<int, 6>()) { return x; }() == 1); }
template void instantiated<int>();
