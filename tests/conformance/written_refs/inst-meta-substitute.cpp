// Per-specialization entries (spec/ast.md §18.9.2, WP-3919): the
// template-id `std::meta::substitute` forms records its rows as any use
// of it would. An alias template's aliased type (`AX`), a class
// template's default template argument (`CD`'s `D`), a template
// template parameter's default (`CT`'s `TT`) and a concept's
// requirement (`HX`) get a row keyed by the template, naming what
// `m::T` resolved them to. A substitution that fails records nothing
// (`can_substitute` of `AX` with `int`), and nothing is a miss.
//@ written-refs: inst-meta-substitute.refs
//@ std: c++26
//@ args: -freflection -I tests/support
//@ skip(clang): clang does not implement P2996 reflection
#include "kiln_meta.h"
struct Base { struct X { int v; }; template <class> struct Z { int m; }; };
namespace m { struct T : Base {}; }
template <class T> using AX = typename T::X;
template <class T> struct CX { typename T::X v; };
template <class T, class D = typename T::X> struct CD { D v; };
template <class T, template <class> class TT = T::template Z> struct CT { TT<int> z; };
template <class T> concept HX = requires { typename T::X; };
using R1 = [:std::meta::substitute(^^AX, {^^m::T}):];
using R2 = [:std::meta::substitute(^^CX, {^^m::T}):];
using R3 = [:std::meta::substitute(^^CD, {^^m::T}):];
using R4 = [:std::meta::substitute(^^CT, {^^m::T}):];
R1 r1{};
R2 r2{};
R3 r3{};
R4 r4{};
static_assert([:std::meta::substitute(^^HX, {^^m::T}):]);
static_assert(!std::meta::can_substitute(^^AX, {^^int}));
