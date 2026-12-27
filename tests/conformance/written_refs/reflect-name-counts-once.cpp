// The name in a reflect-expression's operand has an entry and a row in the key
// that reads it (WP-5560). A miss counted beside it is that of the value of an
// expression over the name, one for all of them (spec/ast.md 18.9.4).
// [expr.reflect], [temp.constr.atomic].
//@ std: c++26
//@ args: -freflection -fkiln-written-ref-keys
//@ written-refs: reflect-name-counts-once.refs
//@ skip(clang): clang does not implement P2996 reflection

using info = decltype(^^int);
struct S {
  int size;
};
consteval bool ok(info) { return true; }

template <class T> requires(^^T::size != ^^int) constexpr int value(T) { return 1; }
static_assert(value(S{}) == 1);

template <class T> requires((^^T::size != ^^int) && ok(^^T::size)) constexpr int both(T) { return 1; }
static_assert(both(S{}) == 1);

template <class T> concept C = requires { ^^T::size; };
static_assert(C<S>);
static_assert(!C<int>);

template <class T> requires(sizeof(^^T::size) == sizeof(info)) constexpr int size(T) { return 1; }
static_assert(size(S{}) == 1);

template <class T> using al = decltype((^^T::size, ^^T::size));
static_assert(sizeof(al<S>) == sizeof(info));
