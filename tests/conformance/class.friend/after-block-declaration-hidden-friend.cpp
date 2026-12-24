// [dcl.meaning.general]/2, [namespace.memdef]/3: a friend qualified by a
// namespace redeclares the hidden friend of the namespace, not the function
// of an inline namespace that a block-scope declaration declared. WP-5751.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang finds the block-scope declaration and reports the return type
namespace a {
struct A {};
inline namespace i { void f() { long h(A); } }
struct Z { friend int h(A); };
struct S { friend int a::h(A); };
}
