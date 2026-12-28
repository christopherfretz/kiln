// [temp.arg.explicit], [temp.deduct.call]. Deduction extends the explicit pack prefix.
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-5771 F23 follow-up, the left operand sees the one-element prefix before deduction
//@ skip(clang): Clang also checks the prefix before deduction
struct X {}; struct Y {}; template <bool> struct B {};
template <class T> concept one = sizeof(T) == 1;
template <int N> constexpr bool chk() { static_assert(N == 2, "early"); return true; }
template <class... Ts> constexpr int f(B<requires { requires chk<sizeof...(Ts)>() && (... && one<Ts>); }> *, Ts...) { return 1; }
static_assert(f<X>(nullptr, X(), Y()) == 1);
