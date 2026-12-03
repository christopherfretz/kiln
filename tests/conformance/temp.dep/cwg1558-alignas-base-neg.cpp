// CWG 1558 ([temp.dep.constexpr]/2, [temp.dep.type]/9): `sizeof(I *)` inside
// `alignas(...)` and a base-specifier template argument `B<sizeof(I *)>` is
// instantiation-dependent; substituting `W<n::S>` must diagnose the missing
// `n::S::Nope`, matching GCC 16.1 and the standard.
//@ expect: compile-fail
//@ oracle: gcc
//@ xfail(clang): clang 19 and 22 prematurely fold non-value-dependent sizeof(void_t<typename T::Nope> *) in alignas and base-specifier template arguments
//@ args: -std=c++23
//@ diag: 17 error "no type named 'Nope' in 'n::S'"
//@ diag: 21 error "no type named 'Nope' in 'n::S'"

struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class...> using void_t = void;
#define I void_t<typename T::Nope>

template <class T> struct WAlign { alignas(sizeof(I *)) char c; };
WAlign<n::S> wa;

template <int> struct B {};
template <class T> struct WBase : B<sizeof(I *)> {};
WBase<n::S> wb;
