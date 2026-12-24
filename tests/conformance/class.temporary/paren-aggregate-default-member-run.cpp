// [class.temporary]/6: the exception for a reference element of an
// aggregate initialized from a parenthesized expression-list, with default
// member initializers: a member's own `Agg(mk())` never extends, and a
// reference member left to its default member initializer extends in
// `x{1}`, not in `x(1)`. GCC 13 and 16.1 agree. clang 19 and 22 extend in
// `x(1)`; clang 22 also extends in `a = Agg(mk())`.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang extends the temporary of a default member initializer in a parenthesized initialization
//@ stdout: ~5 - ~6 ~10 |
//@ stdout: - ~7 ~10 |
//@ stdout: ~7 - ~10 |
extern "C" int printf(const char *, ...);
struct Y {
  int v;
  Y(int v) : v(v) {}
  Y(const Y &) = delete;
  ~Y() { printf("~%d ", v); }
};
Y mk(int i) { return Y(i); }
struct Agg { const Y &r; };
struct Dmi { int k; Agg a = Agg(mk(5)); Agg b{mk(6)}; };
struct DmiRef { int k; const Y &r = mk(7); };
#define T(...)                                                                 \
  {                                                                            \
    Y a(10);                                                                   \
    __VA_ARGS__;                                                               \
    printf("- ");                                                              \
  }                                                                            \
  printf("|\n");
int main() {
  T(Dmi x{1})
  T(DmiRef x{1})
  T(DmiRef x(1))
}
