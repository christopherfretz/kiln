// Types written in a redeclaration (spec/ast.md §18.9.1 "Completeness",
// spec/sema-templates.md §5.8, WP-3919): an out-of-line member
// function's parameter and return types, a static data member's
// out-of-line definition, a function template declared and then defined,
// and a variable template's declared type each get their own row at
// their own occurrence, keyed by the member, the specialization or the
// variable; a friend's elaborated type gets its row after `friend`.
//@ written-refs: spec-redecl-types.refs
//@ args: -fkiln-written-refs
//@ std: c++20
struct S { struct X { int v; }; struct Y { int v; }; };
template <class T> struct C {
  int g(typename T::X);
  typename T::X h();
  struct In;
  static typename T::X vs;
  friend struct T::Y;
};
template <class T> int C<T>::g(typename T::X x) { typename T::X y = x; return y.v; }
template <class T> typename T::X C<T>::h() { return {}; }
template <class T> struct C<T>::In { typename T::X m; };
template <class T> typename T::X C<T>::vs = {};
template <class T> typename T::X fd(T);
template <class T> typename T::X fd(T) { return {}; }
template <class T> typename T::X vt = typename T::X{};
int a = C<S>{}.g({}) + C<S>{}.h().v + C<S>::In{}.m.v + C<S>::vs.v + fd(S{}).v + vt<S>.v;
