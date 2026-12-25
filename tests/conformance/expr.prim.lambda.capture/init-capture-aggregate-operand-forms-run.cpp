// [class.temporary]/6, [expr.prim.lambda.capture]/6, [basic.lval]/2: an
// init-capture extends what the reference member of its aggregate binds
// also where the aggregate is the value of a comma expression,
// `__extension__`, `_Generic` or `__builtin_choose_expr` (as clang). A
// variable of the aggregate type does not (the last forms, as clang).
//@ expect: run
//@ std: c++20
//@ args: -Wno-unused-value -Wno-c11-extensions
//@ skip(gcc): `_Generic` and `__builtin_choose_expr` are not available in C++
extern "C" int printf(const char *, ...);
struct Y {
  int v;
  Y(int v) : v(v) {}
  Y(const Y &) = delete;
  ~Y() { printf("~%d ", v); }
};
Y mk(int i) { return Y(i); }
struct Agg { const Y &r; };
struct W { Agg a; int k; };
#define T(...)                                                                 \
  {                                                                            \
    Y a(10);                                                                   \
    __VA_ARGS__;                                                               \
    Y b(20);                                                                   \
    printf("- ");                                                              \
  }                                                                            \
  printf("|\n");
int main() {
  T(auto l = [z = (0, Agg{mk(1)})] {})
  T(auto l = [z = __extension__ Agg{mk(1)}] {})
  T(auto l = [z = _Generic(0, int: Agg{mk(1)})] {})
  T(auto l = [z = __builtin_choose_expr(1, Agg{mk(1)}, 0)] {})
  T(auto l = [&z = static_cast<const Agg &>((0, Agg{mk(1)}))] {})
  T(auto l = [z = W{(0, Agg{mk(1)}), 2}] {})
  T(auto l = [z = [y = (0, Agg{mk(1)})] {}] {})
  T(static auto l = [z = (0, Agg{mk(1)})] {})
  T(auto l = [z = (0, Agg(mk(1)))] {})
  T(Agg x = (0, Agg{mk(1)}))
  T(Agg x = __extension__ Agg{mk(1)})
  T(Agg x = _Generic(0, int: Agg{mk(1)}))
  T(Agg x = __builtin_choose_expr(1, Agg{mk(1)}, 0))
}
