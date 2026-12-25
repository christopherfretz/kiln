// [class.temporary]/6, [dcl.init.general]/16.5: the exception for a
// parenthesized expression-list is about an aggregate of class type. An
// array initialized from one copy-initializes each element from its
// expression, so a braced element extends what it binds to the array's
// lifetime. A class's own parenthesized list inside does not, and neither
// does a written `Agg{...}` element (as clang and GCC), unless a reference
// binds it or it is an arm of a conditional (as clang).
//@ expect: run
//@ std: c++20
//@ xfail(gcc): GCC 14 and 16.1 destroy the temporaries of every element of the parenthesized list early
extern "C" int printf(const char *, ...);
namespace std {
template <class T> struct initializer_list {
  const T *b;
  decltype(sizeof 0) n;
};
}
struct Y {
  int v;
  Y(int v) : v(v) {}
  Y(const Y &) = delete;
  ~Y() {
    printf("~%d ", v);
    v = -1;
  }
};
Y mk(int i) { return Y(i); }
struct Agg { const Y &r; };
struct Two { Agg a; int k; };
struct Pair { Agg a[2]; };
struct D { int k; const Y &r = mk(k); };
struct Rvalue { Y &&r; };
struct RefAgg { const Agg &a; int k; };
struct Der : Agg { int k; };
struct List { std::initializer_list<Agg> l; int k; };
using RY = const Y &;
using XY = Y &&;
#define T(...)                                                                 \
  {                                                                            \
    Y a(10);                                                                   \
    __VA_ARGS__;                                                               \
    Y b(20);                                                                   \
    printf("- ");                                                              \
  }                                                                            \
  printf("|\n");
template <class A> void tmpl() { T(A x[]({mk(1)}, {mk(2)})) }
Agg g[]({mk(31)}, {mk(32)});
namespace n { Agg g[2]({mk(33)}, {mk(34)}); }
void local() {
  static Agg s[]({mk(35)}, {mk(36)});
  printf("%d %d ", s[0].r.v, s[1].r.v);
}
int main() {
  printf("%d %d %d %d |\n", g[0].r.v, g[1].r.v, n::g[0].r.v, n::g[1].r.v);
  T(Agg x[]({mk(1)}, {mk(2)}); printf("read%d %d ", x[0].r.v, x[1].r.v))
  T(Agg x[2]({mk(1)}, {mk(2)}))
  T(const Agg x[2]({mk(1)}, {mk(2)}))
  T(Agg x[1][2]({{mk(1)}, {mk(2)}}))
  T(Two x[]({{mk(1)}, 1}, {{mk(2)}, 2}))
  T(Pair x[1]({{{mk(1)}, {mk(2)}}}))
  T(D x[]({1}, {2}))
  T(for (int i = 1; i < 3; ++i) { Agg x[1]({mk(i)}); printf("body "); })
  tmpl<Agg>();
  // Through a written `T(...)` or `T{...}` that a reference binds.
  T(Agg x[2]({RY(mk(1))}, {mk(2)}); printf("read%d %d ", x[0].r.v, x[1].r.v))
  T(Agg x[2]({RY{mk(1)}}, {mk(2)}))
  T(Rvalue x[2]({XY(mk(1))}, {mk(2)}))
  T(Agg x[2]({(0, RY(mk(1)))}, {mk(2)}))
  T(Agg x[2]({a.v ? RY(mk(1)) : RY(mk(2))}, {mk(3)}))
  T(Agg x[2]({RY(Y(1))}, {mk(2)}))
  T(Agg x[1][2]({{RY(mk(1))}, {mk(2)}}))
  T(Two x[2]({{RY(mk(1))}, 1}, {{mk(2)}, 2}))
  T(Der x[1]({{RY(mk(1))}, 1}))
  T(RefAgg x[]({Agg{mk(1)}, 1}))
  T(List x[1]({{Agg{mk(1)}, {RY(mk(2))}}, 1}))
  T(static Agg x[2]({RY(mk(41))}, {mk(42)}))
  // The arms of a conditional.
  T(Agg x[2](a.v ? Agg{mk(1)} : Agg{mk(2)}, {mk(3)}))
  T(Agg x[2]((a.v ? Agg{mk(1)} : Agg{mk(2)}), {mk(3)}))
  T(Two x[1]({a.v ? Agg{mk(1)} : Agg{mk(2)}, 1}))
  T(Two x[1](a.v ? Two{Agg{mk(1)}, 1} : Two{{mk(2)}, 1}))
  T(Agg x[2](a.v ? Agg(mk(1)) : Agg{mk(2)}, {mk(3)}))
  // A class's parenthesized list, and a written element.
  T(Agg x[2](Agg{mk(1)}, Agg{mk(2)}))
  T(Agg x[2]({mk(1)}, Agg{mk(2)}))
  T(Agg x[2](Agg(mk(1)), Agg(mk(2))))
  T(Two x[1]({Agg(mk(1)), 1}))
  T(Two x[1]({Agg{mk(1)}, 1}))
  T(Pair x[1]({{Agg{mk(1)}, {RY(mk(2))}}}))
  T(RefAgg x[]({Agg(mk(1)), 1}))
  T(Two x({mk(1)}, 2))
  T(Pair x({{mk(1)}, {mk(2)}}))
  local();
  local();
  printf("main ");
}
