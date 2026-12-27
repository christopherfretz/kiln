// [except.spec]/13: `__is_nothrow_invocable` over types that depend on no
// template parameter counts the exception specification of the implicit
// copy constructor of a by-value parameter, also where a template is
// defined, where kiln answered "can throw" (WP-5832).
//@ std: c++20
//@ expect: run
//@ oracle: gcc
//@ skip(clang): clang has no such builtin
struct X { X() noexcept; X(const X &) noexcept; ~X(); };
struct Y { Y(); Y(const Y &); };
struct Z { X x; };
struct T { Y y; };
template <class Q> constexpr bool vz = __is_nothrow_invocable(void (*)(Z) noexcept, const Z &);
template <class Q> constexpr bool vt = __is_nothrow_invocable(void (*)(T) noexcept, const T &);
static_assert(vz<int> && !vt<int>);
int main() {}
