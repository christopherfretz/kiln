// In the qualifier of `a->TS<...>::m()` on an array of the current instantiation, a name
// that is missing from what the definition found is left to the instantiation. That holds
// for the names of this qualifier, not for a qualified name in its template arguments:
// `N2::Q` is looked up in the namespace, where no instantiation finds it (WP-5792).
//@ expect: compile-fail
//@ diag: 10 error "no member named 'Q' in namespace 'N2'"
namespace N2 {}
template <int> struct TS { int m(); };
template <class T> struct C : T {
  int f() { C a[1]; return a->TS<sizeof(N2::Q::v)>::m(); }
};
