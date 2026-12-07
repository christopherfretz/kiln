// [expr.reflect]/7: a conversion-function-id naming a non-dependent
// canonical target through an alias template (`operator void_t<T>*`)
// reflects the canonical conversion function `S::operator void*` (WP-4704).
//@ expect: compile-ok
//@ std: c++26
//@ args: -freflection
//@ oracle: gcc
//@ skip(clang): clang does not implement P2996 reflection
template<class...> using void_t = void;
struct S { operator void*() const { return nullptr; } };
template<class T> consteval auto r() { return ^^S::operator void_t<T>*; }
static_assert(r<int>() == ^^S::operator void*);
