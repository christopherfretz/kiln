// The candidates of a substitution that runs again (spec/ast.md §18.13.11,
// §18.14.12, WP-5763). A key has the rows of its first run; what a later
// run finds beside that is added to them, since a function declared in
// between can change what the later run does.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: call-candidates-keys.refs
namespace acme { struct E { int v; }; int touch(E); int operator+(E, E); }

// A deduction that fails is tried again, and its rows are made again.
template <class T> auto f(T t) -> decltype(touch(t), typename T::none());
template <class T> auto g(T t) -> decltype(t + t, typename T::none());
int f(...);
int g(...);
int f1 = f(acme::E{});
int g1 = g(acme::E{});

// A default argument substituted again, a further `touch` declared: a second row.
template <class T, class U = decltype(touch(T{}))> struct D {};
D<acme::E> d1;

namespace acme { struct L { L(E); }; int touch(L); int operator+(L, L); }
int f2 = f(acme::E{});
int g2 = g(acme::E{});
D<acme::E> d2;

// No candidate fits: the row has what the lookups found all the same. Its
// routes name them, so the dump prints the set only for its `incomplete`.
namespace acme { int miss(E, int); template <class T> int miss(T *, int); }
template <class T> struct K {};
template <class T> int tf(int);
template <class T> auto h(T t) -> decltype(miss(t, &tf<K<int>>));
int h(...);
int h1 = h(acme::E{});
