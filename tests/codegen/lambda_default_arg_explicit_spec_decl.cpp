// Itanium §5.1.8, clang `getCurrentMangleNumberContext` `DefaultArgument`
// (WP-3942): an explicit specialization declared outside its class (of a
// member function template, or of a member of a class template
// specialization) is its own latest declaration, so the default argument
// instantiated for it is not one in a class definition: its closure has
// no number and is internal (`_ZZN1G1fIiEEiiENK3$_0clEv`,
// `_ZZN1CIiE1fEiENK3$_0clEv`), not a `linkonce_odr` `…Ed_NKUlvE_…`.
// The explicit specialization is declared, not defined, in this unit.
template <class T> int g(T t) { return t(); }
struct G { template <class T> static int f(int = g([] { return 5; })); };
template <> int G::f<int>(int);
int a4() { return G::f<int>(); }
template <class T> struct C { static int f(int = g([] { return 6; })); };
template <> int C<int>::f(int);
int a5() { return C<int>::f(); }
