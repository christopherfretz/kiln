// WP-5868. The same for noexcept(assignment), noexcept(delete) and a requires-expression: every value is 1; kiln gives 2.
template <class Q> Q &&dv() noexcept;
struct X { X() noexcept; ~X(); X &operator=(const X &) noexcept; };
struct Z { X x; };
struct Z1 { X x; }; struct Z2 { X x; };
template <class T> constexpr int a = noexcept(dv<Z &>() = dv<const Z &>()) ? 1 : 2;
template <class T> constexpr int b = noexcept(delete dv<Z1 *>()) ? 1 : 2;
template <class T> constexpr int c = requires { { dv<Z2 &>() = dv<const Z2 &>() } noexcept; } ? 1 : 2;
extern "C" int printf(const char *, ...);
int main() { printf("%d %d %d\n", a<int>, b<int>, c<int>); }
