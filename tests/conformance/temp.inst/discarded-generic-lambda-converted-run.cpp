// [stmt.if]/2 (WP-5852, WP-5982): a generic lambda in a discarded statement that
// cannot be constexpr and is only converted to a function pointer. clang
// instantiates its call operator for the conversion, so what the body names
// starts. clang 22 and 19, and kiln before WP-5852: 1 2 3; GCC 14 and kiln with
// -fclang-compat=22: nothing; kiln with -fclang-compat=19: 3, the initializer
// of a pointer, but neither an argument (1) nor a static_cast (2). In C++14
// clang 22 starts nothing, clang 19 only 3.
//@ expect: run
//@ std: c++17
//@ oracle: none
//@ xfail(kiln): WP-5982, a generic lambda converted to a function pointer in a discarded statement starts nothing
extern "C" int printf(const char *, ...);
int order[16], n;
int start(int i) { return order[n++] = i; }
template <int N> int v = start(N);
struct NotLiteral {
  int z;
  NotLiteral(int a) : z(a) {}
};
int call(int (*p)(int)) { return p(1); }
int discarded() {
  if constexpr (false) {
    call([](auto) -> int { NotLiteral c{v<1>}; return c.z; });
    (void)static_cast<int (*)(int)>([](auto) -> int { NotLiteral c{v<2>}; return c.z; });
    int (*p)(int) = [](auto) -> int { NotLiteral c{v<3>}; return c.z; };
    (void)p;
  }
  return 0;
}
// Fails for kiln's present answers, nothing or 3 alone, only: any other answer
// is an XPASS.
int main() {
  for (int i = 0; i < n; ++i) printf("%d ", order[i]);
  return n == 0 || (n == 1 && order[0] == 3);
}
