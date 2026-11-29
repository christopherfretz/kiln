// [temp.friend]/1.3, [class.mem.general]/7, [basic.scope.param]/1: a
// dependent friend function template specialization's late-parsed
// noexcept-specifier is replayed with the declarator's parameters in scope
// (`A` accepts `t`; `B` diagnoses undeclared `u`, proving the tokens are
// parsed rather than dropped).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 17:45 error "use of undeclared identifier 'u'"
constexpr int f(int) { return 0; }
constexpr int f(long) { return 0; }
template<class T> void g(T) noexcept(noexcept(f(T()))) {}
template<class T> struct A {
  friend void g<T>(T t) noexcept(noexcept(f(t)));
};
A<short> a;
template<class T> struct B {
  friend void g<T>(T t) noexcept(noexcept(f(u)));
};
