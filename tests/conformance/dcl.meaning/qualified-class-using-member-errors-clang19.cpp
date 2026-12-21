// [dcl.meaning.general]/3, [class.mfct]/3: clang 19 omits the class-defined
// note (clang 22: qualified-class-using-member-errors.cpp; WP-4597).
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang<22
//@ diag: 17:15 error "out-of-line definition of 'm' does not match any declaration in 'Derived'"
//@ diag: 18:10 error "out-of-line definition of 'Derived' does not match any declaration in 'Derived'"
//@ diag: 21:32 error "out-of-line definition of 'm' does not match any declaration in 'DerivedT<int>'"

struct Base {
  Base() = default;
  Base(int);
  void m();
};

struct Derived : Base { using Base::Base; using Base::m; };
void Derived::m() {}
Derived::Derived(int) {}

template<class T> struct DerivedT : Base { using Base::m; };
template<> void DerivedT<int>::m() {}
