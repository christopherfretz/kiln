// Fault (e), WP-5871: the exception specification needs itself. kiln gives 1; clang 22 gives 2; clang 19 and g++ reject.
template <class U> struct Y { Y(const Y &) noexcept(__is_nothrow_constructible(Y, const Y &)); };
extern "C" int printf(const char *, ...);
int main() { printf("%d\n", __is_nothrow_constructible(Y<int>, const Y<int> &) ? 1 : 2); }
