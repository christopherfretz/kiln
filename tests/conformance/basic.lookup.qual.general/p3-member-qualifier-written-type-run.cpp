// [basic.lookup.qual.general]/2-3, [temp.dep.expr]/3: `auto(h.z)` and the list `{h.z}` have the
// type of an operand that is not known at the definition, `std::initializer_list<int>{h.z}` and
// `(std::initializer_list<int>){h.z}` have the type that is written. As in clang 19 and 22
// (WP-6021).
// GCC keeps the definition's (docs/status/deviations.md, WP-6021).
// Three operands are macros, since `xtask extents` compares source ranges with clang's: that of
// `List{e}.size()` starts at the brace in kiln (WP-6598), and for `auto(e)` and `auto{e}` in a
// template clang has another node (noted at WP-6424 as suspected, not traced).
//@ expect: run
//@ std: c++23
//@ stdout: 50 50 50 50 | 4 4 4 4 4 4
extern "C" int printf(const char *, ...);
namespace std {
template <class E> class initializer_list {
  const E *p;
  decltype(sizeof(0)) n;
public:
  constexpr decltype(sizeof(0)) size() const { return n; }
};
}
using List = std::initializer_list<int>;
struct B1 { int m() { return 4; } };
struct B2 { int m() { return 50; } };
namespace N { using B = B1; }
struct X : B2 { struct N { using B = B2; }; };
int zero(List) { return 0; }
#define DECAY auto(h.z)
#define DECAY_LIST auto{h.z}
#define SIZE List{h.z}.size()
template <class T> struct C : T, B1 {
  struct H { int z; };
  C *a[4];
  void f(H h) {
    auto i = {h.z};
    printf("%d %d %d %d | ", a[DECAY]->N::B::m(), a[DECAY_LIST]->N::B::m(),
           a[zero({h.z})]->N::B::m(), a[i.size() - 1]->N::B::m());
    auto k = List{h.z};
    List j = {h.z};
    printf("%d %d %d %d %d %d\n", a[SIZE - 1]->N::B::m(),
           a[zero(List{h.z})]->N::B::m(), a[zero((List{h.z}))]->N::B::m(),
           a[k.size() - 1]->N::B::m(), a[j.size() - 1]->N::B::m(),
           a[zero((List){h.z})]->N::B::m());
  }
};
int main() {
  C<X> c;
  for (C<X> *&p : c.a) p = &c;
  c.f({0});
}
