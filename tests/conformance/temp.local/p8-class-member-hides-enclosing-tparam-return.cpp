// [temp.local]/8: in an out-of-line definition of a member of a class template,
// a member of the class (or a base) hides an enclosing class template parameter
// inside the class's scope, whereas the leading return type before the
// declarator-id lies outside class scope and binds to the template parameter.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 16:28 error "return type of out-of-line definition of 'S::g' differs from that in the declaration"
//@ diag: 14:5 note "previous declaration is here"
struct Base {
  struct T { int v[10]; };
};
template <class T> struct S : Base {
  T g();
};
template <class T> T S<T>::g() { return T{}; }
