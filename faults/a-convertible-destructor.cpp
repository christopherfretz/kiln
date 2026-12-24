// Fault (a), WP-5832: the result's destructor can throw. Both values are 2; kiln gives 1. No template needed.
struct Z { Z() noexcept; Z(const Z &) noexcept; Z(Z &&) noexcept; ~Z() noexcept(false); };
extern "C" int printf(const char *, ...);
int main() { printf("%d %d\n", __is_nothrow_convertible(Z, Z) ? 1 : 2, __is_nothrow_convertible(const Z &, Z) ? 1 : 2); }
