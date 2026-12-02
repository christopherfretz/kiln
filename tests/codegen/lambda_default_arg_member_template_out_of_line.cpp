// Itanium §5.1.8, clang `getCurrentMangleNumberContext` `DefaultArgument`
// (WP-3942): a member function template's specialization formed while
// only the in-class declaration exists numbers its default argument's
// closure per parameter (`_ZZN2DM1fIcEEiiEd_NKUlvE_clEv`, `linkonce_odr`);
// one formed after the out-of-line definition (clang forms it from the
// template's latest declaration, whose lexical context is the namespace)
// does not: `_ZZN2DM1fIiEEiiENK3$_0clEv`, `internal`.
template <class T> int g(T t) { return t(); }
struct DM { template <class T> static int f(int x = g([] { return 8; })); };
int before() { return DM::f<char>(); }
template <class T> int DM::f(int x) { return x; }
int use() { return DM::f<int>(); }
