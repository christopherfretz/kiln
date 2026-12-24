// Fault (c), WP-5869: a conversion function that returns an abstract class cannot be called. Every value is 2; kiln gives 1.
struct Z { virtual void f() = 0; Z &operator=(const Z &) noexcept; };
struct W { operator Z() noexcept; };
extern "C" int printf(const char *, ...);
int main() { printf("%d %d %d\n", __is_assignable(Z &, W) ? 1 : 2, __is_nothrow_assignable(Z &, W) ? 1 : 2, __is_constructible(const Z &, W) ? 1 : 2); }
