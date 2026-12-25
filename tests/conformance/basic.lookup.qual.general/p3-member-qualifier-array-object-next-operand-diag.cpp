// What `a->`, on an array of the current instantiation, leaves to the instantiation ends
// with its qualifier: the `Q` of the next operand, `N2::Q::s()`, is missing from a
// namespace and is an error at the definition (WP-5792).
//@ expect: compile-fail
//@ diag: 9 error "no member named 'Q' in namespace 'N2'"
namespace N2 {}
template <int> struct TS { static constexpr int v = 1; };
template <class T> struct C : T {
  int f() { C a[1]; return a->TS<1>::v + N2::Q::s(); }
};
