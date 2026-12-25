// [class.temporary]/6, [expr.prim.lambda.capture]/6: a capture `D(1)`
// whose member initializer binds a temporary. A closure of static storage
// duration does not extend it: the initialization is parenthesized. That
// of `D{1}` is extended by clang from 20 on, not by clang 19 (the
// expected output is that of the clang of the level). An automatic
// closure extends both.
//@ expect: run
//@ std: c++20
//@ xfail(gcc): GCC 14 and 16.1 do not extend the temporary of a parenthesized initialization
extern "C" int printf(const char *, ...);
struct Y {
  int v;
  Y(int v) : v(v) {}
  Y(const Y &) = delete;
  ~Y() { printf("~%d ", v); }
};
Y mk(int i) { return Y(i); }
struct D { int k; const Y &r = mk(k); };
struct W { D d; int k; };
#define T(...)                                                                 \
  {                                                                            \
    __VA_ARGS__;                                                               \
    printf("- ");                                                              \
  }                                                                            \
  printf("|\n");
auto g = [a = D(41)] {};
auto h = [&a = static_cast<const D &>(D(42))] {};
auto i = [a = D{43}] {};
int main() {
  printf("main %d %d %d |\n", (void *)&g == nullptr, (void *)&h == nullptr, (void *)&i == nullptr);
  T(static auto x = [a = D(1)] {})
  T(static auto x = [&a = static_cast<const D &>(D(2))] {})
  T(static auto x = [a = W{D(3), 1}] {})
  T(static auto x = [a = W(D(4), 1)] {})
  T(static auto x = [a = [b = D(5)] {}] {})
  T(static const auto &x = [a = D(6)] {})
  T(thread_local auto x = [&a = static_cast<const D &>(D(7))] {})
  T(static auto x = [a = D{8}] {})
  T(static auto x = [&a = static_cast<const D &>(D{9})] {})
  T(auto x = [a = D(10)] {})
  T(auto x = [a = D{11}] {})
}
