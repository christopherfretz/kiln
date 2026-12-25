// [expr.prim.lambda.capture]/6, [class.temporary]/6: what a reference
// init-capture binds lives as long as the closure object: that of a
// variable, of a reference bound to the closure, of an aggregate's
// member; with a closure that is itself a temporary, to the end of its
// full-expression. A copy of the closure refers to the same temporary.
//@ expect: run
//@ std: c++20
//@ xfail(gcc): GCC 16.1 destroys the temporary early when the lambda-expression is a comma expression's right operand or an arm of a conditional
extern "C" int printf(const char *, ...);
// Counts constructions and destructions: every object is destroyed
// exactly once.
int made, gone, twice;
struct Y {
  int v;
  Y *self;
  Y(int v) : v(v), self(this) { ++made; }
  Y(const Y &o) : v(o.v), self(this) { ++made; }
  ~Y() {
    if (self != this) ++twice;
    self = nullptr;
    ++gone;
    printf("~%d ", v);
  }
};
Y mk(int i) { return Y(i); }
void check() { printf("%s|\n", made == gone && twice == 0 ? "" : "COUNT "); }
#define L [&z = static_cast<const Y &>(mk(1))] { printf("use%d ", z.v); }
template <class T> struct G { T m; int k; };
template <class T> G(T, int) -> G<T>;
template <class T> struct H { const T &m; int k; };
template <class T> H(const T &, int) -> H<T>;
template <class T> struct Hold { T m; Hold(T &&t) : m(static_cast<T &&>(t)) {} };
template <class T> void call(const T &t) { t(); }
auto ret() { return L; }
#define T(...)                                                                 \
  {                                                                            \
    {                                                                          \
      Y a(10);                                                                 \
      __VA_ARGS__                                                              \
    }                                                                          \
    check();                                                                   \
  }
struct This {
  int k = 5;
  void f() {
    auto l = [*this, &z = static_cast<const Y &>(mk(2))] { printf("use%d ", z.v + k); };
    Y b(20);
    l();
  }
};
int main() {
  T(auto l(L); Y b(20); l();)
  T(auto l = (L); Y b(20); l();)
  T(auto l = (printf("x "), [&z = static_cast<const Y &>(mk(1))] { printf("use%d ", z.v); }); Y b(20); l();)
  T(auto l = __extension__ [&z = static_cast<const Y &>(mk(1))] { printf("use%d ", z.v); }; Y b(20); l();)
  T(auto l = __builtin_choose_expr(1, L, 0); Y b(20); l();)
  T(auto l = _Generic(0, int: L); Y b(20); l();)
  T(auto l = a.v ? L : throw 1; Y b(20); l();)
  T(const auto &l = L; Y b(20); l();)
  T(auto &&l = L; Y b(20); l();)
  T(G g{L, 1}; Y b(20); g.m();)
  T(G g = {L, 1}; Y b(20); g.m();)
  T(H h{L, 1}; Y b(20); h.m();)
  T(auto l = L; auto m = l; Y b(20); m(); l();)
  T(if (auto l = L; a.v) { l(); Y b(20); } printf("x ");)
  T(int n = ({ auto l = L; l(); 5; }); Y b(20);)
  T(auto l = [&z = static_cast<const Y &>(mk(3))](auto q) { printf("use%d ", z.v + q); }; Y b(20); l(1); l(2L);)
  T(auto l = [&z = static_cast<const Y &>(mk(4))] {
      auto m = [&w = static_cast<const Y &>(mk(z.v + 1))] { printf("use%d ", w.v); };
      m();
    }; Y b(20); l();)
  T(This{}.f();)
  // The closure is a temporary, or a parameter: the end of the
  // full-expression.
  T(L(); Y b(20);)
  T(L; Y b(20);)
  T(call(L); Y b(20);)
  T(auto l = ret(); Y b(20);)
  T(auto *p = new auto(L); Y b(20); delete p;)
  T(Hold h(L); Y b(20);)
  T(G g(L, 1); Y b(20);)
}
