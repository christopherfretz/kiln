// [temp.dep.constexpr]/5 (WP-5147): `&s` of a function template's local
// static is value-dependent, so `-Wpointer-bool-conversion` on its
// conversion to `bool` waits for each specialization, as in clang 19 and
// 22, rather than also warning in the template definition. A comparison
// with a null pointer warns in the definition too (clang's
// `-Wtautological-pointer-compare` looks through the dependence).
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ diag: 21:53 warning "comparison of address of 's' equal to a null pointer is always false"
//@ diag: 19:54 warning "address of 's' will always evaluate to 'true'"
//@ diag: 22:14 note "in instantiation of function template specialization 'g1<int>' requested here"
//@ diag: 20:50 warning "address of 's' will always evaluate to 'true'"
//@ diag: 22:25 note "in instantiation of function template specialization 'g2<int>' requested here"
//@ diag: 21:53 warning "comparison of address of 's' equal to a null pointer is always false"
//@ diag: 22:36 note "in instantiation of function template specialization 'g3<int>' requested here"
//@ diag: 19:54 warning "address of 's' will always evaluate to 'true'"
//@ diag: 22:47 note "in instantiation of function template specialization 'g1<long>' requested here"
template <class T> bool g1() { static int s; return &s; }
template <class T> int g2() { static int s; if (&s) return 1; return 0; }
template <class T> int g3() { static int s; return &s == nullptr; }
void use() { g1<int>(); g2<int>(); g3<int>(); g1<long>(); }
