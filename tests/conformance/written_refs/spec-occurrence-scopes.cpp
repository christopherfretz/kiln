// Occurrences chosen by their written place, never by distance
// (spec/ast.md §18.9.4 "Misses", spec/sema-templates.md §5.8, WP-3919):
// a conversion function's type after `operator`, an enumeration's base
// after its name (a long name, an opaque declaration), and the
// parameter types a call with explicit template arguments substitutes
// before the specialization exists. Members not instantiated
// (`unused`) and a discarded statement get no rows, and no row lands
// on them.
//@ written-refs: spec-occurrence-scopes.refs
//@ args: -fkiln-written-refs
//@ std: c++20
struct S { struct X { int v; operator int() const { return 1; } }; using I = int; };
template <class T> struct C {
  void unused() { typename T::X q; }
  operator typename T::X() const { return {}; }
};
template <class T> struct E3 { void unused() { typename T::I q; } enum En : typename T::I { a }; };
template <class T> struct E4 { enum Enumeration_with_a_long_name : typename T::I { a }; void unused() { typename T::I q; } };
template <class T> struct E5 { enum En : typename T::I; void unused() { typename T::I q; } };
template <class T> int g6(T) { if constexpr (false) { typename T::I a; } typename T::X (*f)(typename T::X) = nullptr; return 0; }
template <class T> void f3(typename T::X, typename T::X, typename T::X) {}
template <class T> void e2(typename T::X, typename T::X) {}
template <class T> void e1(typename T::X) { typename T::X c; }
int a = C<S>{}.operator S::X().v + sizeof(E3<S>) + sizeof(E4<S>) + sizeof(E5<S>) + g6(S{});
void u() { f3<S>({}, {}, {}); e2<S>({}, {}); e1<S>({}); }
