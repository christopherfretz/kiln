// [basic.lookup.qual.general]/2-3, [temp.dep.expr]: forms of an index for which kiln's answer is
// not clang's (docs/status/deviations.md, WP-6021). In the first group clang 19 and 22 know the
// type of the operand (4) and kiln looks `N` up again (WP-6424). In the second one kiln keeps
// the definition's where clang 19 and 22 look again (50), among them `new AA{}`, which has lost
// the bound of the alias; for the last form, the bound in the parameter of a function type, clang
// 19 has 50 and clang 22 has 4. `i` has a dependent type in clang, but the type of `noexcept(i)`
// is `bool` in kiln.
// This pins kiln's answers and does not say that the standard asks for them. The type
// `decltype(noexcept(i))`, `noexcept((__typeof__(own))0)` and `((A){h.z})[0]` are WP-6597.
//@ expect: run
//@ std: c++20
//@ skip(clang): kiln's own answers
//@ stdout: 50 50 50 50 50 50 50 | 4 4 4 4 4 4 4 4 4
extern "C" int printf(const char *, ...);
struct B1 { int m() { return 4; } };
struct B2 { int m() { return 50; } };
namespace N { using B = B1; }
struct X : B2 { struct N { using B = B2; }; };
template <int> struct Arr { int z; };
template <class T> struct C : T, B1 {
  struct H { int z; };
  enum E { zero };
  static constexpr int K = 4;
  static int s() { return 0; }
  int own = 0;
  C *a[4];
  void first(C *p) {
    E e = zero;
    auto k = !p;
    decltype(K) d = 0;
    int z = 0, r[requires { z; }] = {}, t[noexcept(this)] = {}, n[noexcept(s()) + 1] = {};
    printf("%d %d %d %d %d %d %d | ", a[e]->N::B::m(), a[!p && z]->N::B::m(),
           a[k]->N::B::m(), a[d]->N::B::m(), a[r[0]]->N::B::m(), a[t[0]]->N::B::m(),
           a[n[0]]->N::B::m());
  }
  void second(H h) {
    using AA = int[sizeof(h.z)];
    int o[__builtin_offsetof(Arr<sizeof(h.z)>, z) + 1] = {};
    alignas(sizeof(h.z)) int v = 0;
    int l[alignof(v)] = {}, d[] = {[sizeof(h.z) - 4] = 0};
    __typeof__(sizeof(h.z)) t = 0;
    typedef int A[];
    auto i = h.z;
    int m[sizeof(decltype(noexcept(i)))] = {}, q[noexcept((__typeof__(own))0) + 1] = {};
    int (*k)(int[sizeof(h.z)]) = nullptr;
    printf("%d %d %d %d %d %d %d %d %d\n", a[(new AA{})[0]]->N::B::m(), a[o[0]]->N::B::m(),
           a[l[0]]->N::B::m(), a[d[0]]->N::B::m(), a[t + 0]->N::B::m(),
           a[m[0]]->N::B::m(), a[q[0]]->N::B::m(), a[((A){h.z})[0]]->N::B::m(),
           a[k ? 1 : 0]->N::B::m());
  }
};
int main() {
  C<X> c;
  for (C<X> *&p : c.a) p = &c;
  c.first(&c);
  c.second({0});
}
