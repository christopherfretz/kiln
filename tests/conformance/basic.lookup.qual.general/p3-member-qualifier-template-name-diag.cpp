// [basic.lookup.qual.general]/2: `A` of `this->A::m()` names a class template where the
// expression is or in the class itself, and the class has a dependent base: clang 19 and
// 22 and g++ 13, 14 and 16.1 reject it at the definition, and so does kiln (WP-5817).
//@ expect: compile-fail
//@ diag: 12 error "use of class template 'A' requires template arguments"
//@ diag: 13 error "use of class template 'A' requires template arguments"
//@ diag: 16 error "use of class template 'A' requires template arguments"
//@ diag: 20 error "use of class template 'A' requires template arguments"
namespace class_template {
template <class U> struct A;
template <class T> struct C : T {
  int f() { return this->A::m(); }
  int g(C *p) { return p->A::m(); }
};
template <class T> struct P;
template <class T> struct P<T *> : T { int f() { return this->A::m(); } };
}  // namespace class_template
namespace own {
template <class T> struct C : T { template <class U> struct A {};
  int f() { return this->A::m(); } };
}  // namespace own
