// Fault (b), WP-5832: the element's destructor can throw. First value (class): 2 everywhere. Second (array): clang 2, g++ 1, kiln 1.
struct Z { Z() noexcept; ~Z() noexcept(false); };
extern "C" int printf(const char *, ...);
int main() { printf("%d %d\n", __is_nothrow_constructible(Z) ? 1 : 2, __is_nothrow_constructible(Z[2]) ? 1 : 2); }
