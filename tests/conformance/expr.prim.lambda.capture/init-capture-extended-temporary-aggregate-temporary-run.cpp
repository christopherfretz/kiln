// [class.temporary]/6: where the closure, or the aggregate that holds it,
// is a temporary of its own (an argument, an operand, a discarded
// expression, the operand of `new`), what its reference init-capture binds
// dies with the full-expression. So it does when the closure is an element
// of a parenthesized aggregate initialization, `G g(lambda, 1)`, as clang
// 19 and 22 and GCC 14 and 16.1 have it.
//@ expect: run
//@ std: c++20
extern "C" int printf(const char *, ...);
struct Y {
  int v;
  Y(int v) : v(v) { printf("+%d ", v); }
  Y(const Y &) = delete;
  ~Y() { printf("~%d ", v); }
};
Y mk(int i) { return Y(i); }
template <class T> struct G { T m; int k; };
template <class T> G(T, int) -> G<T>;
template <class T> int call(const T &t) { t(); return 0; }
template <class T> T pass(T t) { return t; }
template <class T> struct Hold {
  T m;
  Hold(T &&t) : m(static_cast<T &&>(t)) {}
};
#define L [&z = static_cast<const Y &>(mk(1))] { printf("use%d ", z.v); }
#define T(...)                                                                 \
  {                                                                            \
    Y a(10);                                                                   \
    __VA_ARGS__;                                                               \
    Y b(20);                                                                   \
  }                                                                            \
  printf("|\n");
int main() {
  T(int r = call(L))
  T(int r = G{L, 1}.k)
  T((void)G{L, 1})
  T(G{L, 1})
  T(auto g = pass(G{L, 1}))
  T(auto l = pass(L))
  T(Hold h(L))
  T(int r = (L, 3))
  T(auto *p = new G{L, 1}; delete p)
  T(G g(L, 1))
  T(auto g = G(L, 1))
  T(const auto &g = G(L, 1))
}
