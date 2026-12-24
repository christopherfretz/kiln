// WP-5832. Every value is 1; kiln gives 2 for each (inside a template, non-dependent operand).
struct X { X() noexcept; X(const X &) noexcept; X &operator=(const X &) noexcept; };
struct Z { X x; };
struct Z1 { X x; }; struct Z2 { X x; }; struct Z3 { X x; };
template <class T> constexpr int a = __is_nothrow_constructible(Z) ? 1 : 2;
template <class T> constexpr int b = __is_nothrow_constructible(Z1, const Z1 &) ? 1 : 2;
template <class T> constexpr int c = __is_nothrow_assignable(Z2 &, const Z2 &) ? 1 : 2;
template <class T> constexpr int d = __is_nothrow_convertible(const Z3 &, Z3) ? 1 : 2;
extern "C" int printf(const char *, ...);
int main() { printf("%d %d %d %d\n", a<int>, b<int>, c<int>, d<int>); }
