// A `using enum` shadow that is a member of a scope the unqualified walk
// visits is a route, like a using-declaration's ([enum.udecl]/1,
// [basic.lookup.unqual], spec/ast.md §18.16.1, WP-5587). Every position is
// written twice: the first line introduces the enumerator with `using enum`,
// the second with a using-declaration, and their rows have the same routes.
//@ std: c++20
//@ written-refs: using-enum-unqualified-routes.refs
namespace ext { enum class X { x = 3 }; enum P { p = 5 }; }
struct S { enum class E { c = 6 }; enum U { m = 7 }; };

// The same opening, and another opening of the namespace.
namespace same_e { enum class E { a = 4 }; using enum E; int u() { return static_cast<int>(a); } }
namespace same_d { enum class E { a = 4 }; using E::a;   int u() { return static_cast<int>(a); } }
namespace same_e { int v() { return static_cast<int>(a); } }
namespace same_d { int v() { return static_cast<int>(a); } }
// A nested namespace, a member function in and out of its class.
namespace same_e { namespace in { int u() { return static_cast<int>(a); } } }
namespace same_d { namespace in { int u() { return static_cast<int>(a); } } }
namespace same_e { struct C { int f() { return static_cast<int>(a); } int g(); }; }
namespace same_d { struct C { int f() { return static_cast<int>(a); } int g(); }; }
int same_e::C::g() { return static_cast<int>(a); }
int same_d::C::g() { return static_cast<int>(a); }
// A function template and a class template, instantiated.
namespace same_e { template <class T> int t(T) { return static_cast<int>(a); } }
namespace same_d { template <class T> int t(T) { return static_cast<int>(a); } }
namespace same_e { template <class T> struct D { int m = static_cast<int>(a); }; }
namespace same_d { template <class T> struct D { int m = static_cast<int>(a); }; }
int inst_e() { return same_e::t(1) + same_e::D<int>().m; }
int inst_d() { return same_d::t(1) + same_d::D<int>().m; }
// A default argument, a case label, a constant expression.
namespace same_e { int k(E e = a) { switch (e) { case a: return 1; } return 0; } static_assert(a == E::a); }
namespace same_d { int k(E e = a) { switch (e) { case a: return 1; } return 0; } static_assert(a == E::a); }
// Translation-unit scope, from there and from a namespace.
enum class Ge { ge = 1 }; using enum Ge; int tu_e = static_cast<int>(ge);
enum class Gd { gd = 1 }; using Gd::gd;  int tu_d = static_cast<int>(gd);
namespace from_e { int s = static_cast<int>(ge); }
namespace from_d { int s = static_cast<int>(gd); }
// An enumeration of another namespace, and one named through an alias.
namespace ext_e { using enum ext::X; int s = static_cast<int>(x); }
namespace ext_d { using ext::X::x;   int s = static_cast<int>(x); }
using Alias = ext::X;
namespace alias_e { using enum Alias; int s = static_cast<int>(x); }
namespace alias_d { using Alias::x;   int s = static_cast<int>(x); }
// Class-scope enumerations, scoped and unscoped.
namespace cls_e { using enum S::E; int s = static_cast<int>(c); }
namespace cls_d { using S::E::c;   int s = static_cast<int>(c); }
namespace clu_e { using enum S::U; int s = m; }
namespace clu_d { using S::U::m;   int s = m; }
// An inline namespace, and a linkage specification.
namespace inl_e { inline namespace v1 { using enum ext::X; } int s = static_cast<int>(x); }
namespace inl_d { inline namespace v1 { using ext::X::x;   } int s = static_cast<int>(x); }
namespace lnk_e { extern "C++" { using enum ext::X; } int s = static_cast<int>(x); }
namespace lnk_d { extern "C++" { using ext::X::x;   } int s = static_cast<int>(x); }
// Block scope: the block itself, an inner block, a template, and an
// unscoped enumeration.
int blk_e() { using enum ext::X; { return static_cast<int>(x); } }
int blk_d() { using ext::X::x;   { return static_cast<int>(x); } }
template <class T> int blt_e(T) { using enum ext::X; return static_cast<int>(x); }
template <class T> int blt_d(T) { using ext::X::x;   return static_cast<int>(x); }
int blt() { return blt_e(1) + blt_d(1); }
int blp_e() { using enum ext::P; return p; }
int blp_d() { using ext::P::p;   return p; }
