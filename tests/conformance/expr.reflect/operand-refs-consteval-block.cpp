// The operand of `^^` in a `consteval` block and after a computed scope in
// the written-reference table (WP-5560, spec/ast.md §18.4.1): the entry of
// the name written without `^^`. The other forms are in
// written_refs/reflect-operand*.cpp; these are apart because their nodes
// with a written extent that no walk reaches (the block's synthesized
// condition, the operand of `decltype` in a nested-name-specifier) are
// counted over that directory.
//@ written-refs: operand-refs-consteval-block.refs
//@ std: c++26
//@ args: -freflection
//@ skip(clang): clang does not implement P2996 reflection
using info = decltype(^^int);
struct S { int a; static int s; };
int f();
namespace q { namespace n { int x; } }
consteval void use(info) { }
consteval void take(int S::*) { }

consteval { use(^^f); use(^^S::a); use(^^q::n); use(^^q::n::x); }
consteval { take(&S::a); }
template <class T> struct Y {
  consteval { use(^^T::a); use(^^f); }
};
Y<S> y;

constexpr info r = ^^decltype(S())::s;
constexpr int *control = &decltype(S())::s;
