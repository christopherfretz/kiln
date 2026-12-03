// CWG 1558 ([temp.dep.constexpr]/2, [temp.dep.type]/9): `alignas(...)` and
// base-specifier operands naming an instantiation-dependent but non-dependent
// alias specialization (`void_t<typename T::Nope>`) are substituted on class
// instantiation, diagnosing the missing `n::S::Nope` (matching GCC 16.1 and
// the standard) with an explanatory note that clang accepts the shape.
//@ expect: compile-fail
//@ oracle: gcc
//@ xfail(clang): clang 19 and 22 prematurely fold non-value-dependent void_t<typename T::Nope> in alignas and base-specifier operands
//@ args: -std=c++23
//@ diag: 24 error "no type named 'Nope' in 'n::S'"
//@ diag: 24 note "instantiation-dependent alignas operand is substituted per CWG 1558 (clang accepts this)"
//@ diag: 27 error "no type named 'Nope' in 'n::S'"
//@ diag: 27 note "instantiation-dependent alignas operand is substituted per CWG 1558 (clang accepts this)"
//@ diag: 31 error "no type named 'Nope' in 'n::S'"
//@ diag: 31 note "instantiation-dependent base-specifier operand is substituted per CWG 1558 (clang accepts this)"
//@ diag: 35 error "no type named 'Nope' in 'n::S'"
//@ diag: 35 note "instantiation-dependent base-specifier operand is substituted per CWG 1558 (clang accepts this)"

struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class...> using void_t = void;
#define I void_t<typename T::Nope>

template <class T> struct WAlignExpr { alignas(sizeof(I *)) char c; };
WAlignExpr<n::S> wae;

template <class T> struct WAlignType { alignas(I *) char c; };
WAlignType<n::S> wat;

template <int> struct B {};
template <class T> struct WBaseExpr : B<sizeof(I *)> {};
WBaseExpr<n::S> wbe;

template <class> struct BT {};
template <class T> struct WBaseType : BT<I *> {};
WBaseType<n::S> wbt;
