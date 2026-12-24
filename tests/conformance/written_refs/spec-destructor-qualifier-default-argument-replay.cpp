// The root of an alias key can be substituted a second time in a quiet window
// (spec/ast.md §18.19), and that run records nothing: the relooked template-id of
// a destructor name left a row of the function template `f` itself there (WP-6274).
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys
//@ min-oracle: 22
//@ written-refs: spec-destructor-qualifier-default-argument-replay.refs
template <class T> T dv() noexcept;
namespace N {
template <class> struct W {};
namespace M { template <class> struct W {}; }
}
struct S {
  struct N {
    template <class> using W = S;
    struct M { template <class> using W = S; };
  };
};

// A default template argument, the class's `W` an alias template, the call in an alias.
template <class T, class = decltype(dv<T &>().N::template W<int>::~W<int>())> int f(int);
template <class T> using F = int[sizeof(f<T>(0))];
F<S> f1;
template <class T, class = decltype(dv<T *>()->N::M::template W<int>::~W<int>())> int g(int);
template <class T> using G = int[sizeof(g<T>(0))];
G<S> g1;
template <class T, int = sizeof(dv<T &>().N::template W<int>::~W<int>(), 0)> int h(int);
template <class T> using H = int[sizeof(h<T>(0))];
H<S> h1;

// Controls: a constraint, and the same default argument without the alias.
template <class T> requires (noexcept(dv<T &>().N::template W<int>::~W<int>())) int c(int);
template <class T> using C = int[sizeof(c<T>(0))];
C<S> c1;
template <class T, class = decltype(dv<T &>().N::template W<int>::~W<int>())> int d(int);
int d1 = sizeof(d<S>(0));
