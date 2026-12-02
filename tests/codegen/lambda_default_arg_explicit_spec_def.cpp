// Itanium §5.1.8, clang `getCurrentMangleNumberContext` `DefaultArgument`
// (WP-3942): an explicit specialization defined outside its class (of a
// member function template, or of a member of a class template
// specialization) is its own latest declaration, so the default argument
// instantiated for it is not one in a class definition: its closure has
// no number and is internal (`_ZZN1G1fIiEEiiENK3$_0clEv`,
// `_ZZN1CIiE1fEiENK3$_0clEv`). An implicit specialization of the same
// template formed before the out-of-line definition still numbers it per
// parameter (`_ZZN1G1fIcEEiiEd_NKUlvE_clEv`, `linkonce_odr`).
template <class T> int g(T t) { return t(); }
struct G { template <class T> static int f(int = g([] { return 5; })); };
template <> int G::f<int>(int x) { return x; }
int a3() { return G::f<char>(); }
template <class T> int G::f(int x) { return x; }
int a4() { return G::f<int>(); }
template <class T> struct C { static int f(int = g([] { return 6; })); };
template <> int C<int>::f(int x) { return x; }
int a5() { return C<int>::f(); }
