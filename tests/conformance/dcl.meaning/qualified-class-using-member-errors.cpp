// [dcl.meaning.general]/3, [class.mfct]/3: an out-of-line definition or
// explicit member specialization of a member function or constructor cannot
// match a base member or inheriting constructor introduced only by a
// using-declaration (clang 22 notes the class; clang 19:
// qualified-class-using-member-errors-clang19.cpp; WP-4597).
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang>=22
//@ diag: 23:15 error "out-of-line definition of 'm' does not match any declaration in 'Derived'"
//@ diag: 22:8 note "Derived defined here"
//@ diag: 24:10 error "out-of-line definition of 'Derived' does not match any declaration in 'Derived'"
//@ diag: 22:8 note "Derived defined here"
//@ diag: 27:32 error "out-of-line definition of 'm' does not match any declaration in 'DerivedT<int>'"
//@ diag: 26:26 note "DerivedT defined here"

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
