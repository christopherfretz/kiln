// [class.temporary]/6, [dcl.init.general]/16.6.1: `auto g = G{lambda, 1}`
// initializes `g` itself with the prvalue, so the closure is a member of
// `g` and what its reference init-captures bind is destroyed after `g`,
// in the reverse order of construction with its neighbours
// (docs/status/deviations.md).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 19 and 22 destroy the temporaries at the end of the initializer
//@ xfail(gcc): GCC 14 and 16.1 extend the temporaries too, but destroy them before `g`, and extend none through a conditional
//@ stdout: +10 +1 +2 +20 use1 use2 ~20 ~g ~2 ~1 ~10 |
//@ stdout: +10 +1 +20 use1 ~20 ~g ~1 ~10 |
//@ stdout: +10 +1 +20 use1 ~20 ~g ~1 ~10 |
//@ stdout: +10 +1 +3 +20 use1 ~20 ~g ~g ~3 ~1 ~10 |
//@ stdout: +10 +1 +20 use1 ~20 ~g ~1 ~10 |
extern "C" int printf(const char *, ...);
struct Y {
  int v;
  Y(int v) : v(v) { printf("+%d ", v); }
  Y(const Y &) = delete;
  ~Y() { printf("~%d ", v); }
};
Y mk(int i) { return Y(i); }
void use(const Y &y) { printf("use%d ", y.v); }
struct Bye {
  ~Bye() { printf("~g "); }
};
template <class T> struct G { T m; int k; Bye bye; };
template <class T> G(T, int) -> G<T>;
template <class T, class U> struct Two { T m; U n; };
template <class T, class U> Two(T, U) -> Two<T, U>;
int main() {
  {
    Y a(10);
    auto g = G{[&z = static_cast<const Y &>(mk(1)), &w = static_cast<const Y &>(mk(2))] {
                 use(z);
                 use(w);
               },
               1};
    Y b(20);
    g.m();
  }
  printf("|\n");
  {
    Y a(10);
    G g = G{[&z = static_cast<const Y &>(mk(1))] { use(z); }, 1};
    Y b(20);
    g.m();
  }
  printf("|\n");
  {
    Y a(10);
    auto [m, k, bye] = G{[&z = static_cast<const Y &>(mk(1))] { use(z); }, 1};
    Y b(20);
    m();
  }
  printf("|\n");
  {
    Y a(10);
    auto g = Two{G{[&z = static_cast<const Y &>(mk(1))] { use(z); }, 1},
                 G{[&z = static_cast<const Y &>(mk(3))] { use(z); }, 1}};
    Y b(20);
    g.m.m();
  }
  printf("|\n");
  {
    Y a(10);
    auto g = a.v ? G{[&z = static_cast<const Y &>(mk(1))] { use(z); }, 1} : throw 1;
    Y b(20);
    g.m();
  }
  printf("|\n");
}
