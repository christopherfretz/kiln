// Per-specialization entries (spec/ast.md §18.9.4, WP-3919): a dependent
// name in the head of an alias template or a concept, a template
// template parameter's default `T::template Z` or a type parameter's
// `typename T::X`. Each use that substitutes the default records a row
// naming what it resolved to: `n::S` declares its own `Z` and `X`,
// `m::T` inherits `Base`'s (its naming class `m::T`), so `TA` gets two
// rows under one entry. A template never used (`TU`) records nothing,
// and nothing is a miss.
//@ written-refs: inst-alias-concept-head.refs
//@ std: c++20
struct Base { template <class> struct Z { int m; }; struct X {}; };
namespace n { struct S : Base { template <class> struct Z { int m; }; struct X {}; }; }
namespace m { struct T : Base {}; }
template <class T, template <class> class TT = T::template Z> using TA = int;
TA<n::S> u1 = 0;
TA<m::T> u2 = 0;
template <class T, template <class> class TT = T::template Z> using TB = TT<int>;
TB<n::S> v{};
template <class T, template <class> class TT = T::template Z> concept CC = true;
static_assert(CC<n::S>);
template <class T, class U = typename T::X> concept CX = sizeof(U) > 0;
static_assert(CX<m::T>);
template <class T, class U = typename T::X> using AX = U;
AX<n::S> ax;
template <class T, template <class> class TT = T::template Z> using TU = int;
