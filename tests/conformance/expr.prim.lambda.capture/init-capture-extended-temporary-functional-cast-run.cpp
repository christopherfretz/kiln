// [class.temporary]/6, [dcl.init.aggr], [dcl.init.general]/16.6.1: the
// prvalue `G{lambda, 1}` initializes the variable itself, so the closure
// is a member of the variable and what its reference init-capture binds
// lives as long as the variable (or the structured binding's object). GCC
// 16.1 agrees. clang 19 and 22 extend nothing through a braced functional
// cast (nor for `Agg x = Agg{mk()};`).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang destroys the temporary at the end of the initializer
//@ stdout: use1 ~20 ~1 ~10 |
//@ stdout: use2 ~20 ~2 ~10 |
//@ stdout: use3 ~20 ~3 ~10 |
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
template <class T> struct G { T m; int k; };
template <class T> G(T, int) -> G<T>;
int main() {
  {
    Y a(10);
    auto g = G{[&z = static_cast<const Y &>(mk(1))] { printf("use%d ", z.v); }, 1};
    Y b(20);
    g.m();
  }
  check();
  {
    Y a(10);
    auto [m, k] = G{[&z = static_cast<const Y &>(mk(2))] { printf("use%d ", z.v); }, 1};
    Y b(20);
    m();
  }
  check();
  {
    Y a(10);
    auto &&[m, k] = G{[&z = static_cast<const Y &>(mk(3))] { printf("use%d ", z.v); }, 1};
    Y b(20);
    m();
  }
  check();
}
