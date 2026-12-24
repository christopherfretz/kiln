// What names a reference that divides by zero is folded where it is emitted:
// class objects, references, static locals and members as well as scalars.
struct A { int n; constexpr A(int i) : n(i) {} int v() const { return n; } };
constexpr int arr[2] = {3, 4}; const int &r = arr[1.0 / 0.0 > 0];
constexpr A as[2] = {1, 2}; const A &ra = as[1.0 / 0.0 > 0]; A copy = ra; A cc(ra); const A cs(ra); A list[2] = {ra, A(3)}; int mem = ra.n; const int cmem = ra.n; const int *pm = &ra.n;
struct B { const A &a; int k; }; B b{ra, ra.n}; B b2 = {as[0], r}; struct C { const A &a = ra; }; C c; C c1{}; C c2[2]; const C cs2;
const int &r2 = r; const int &r3 = (r, r); const A &ra2 = ra; const int &rm = ra.n; int A::*x = &A::n; int y = ra.*x;
struct D { int i = r; constexpr ~D() {} }; D d; static D sd; inline D id; template <class T> D td; D *utd = &td<int>;
int f() { static D ld; static const D lcd; static const int &lr = r; static int li = r; return ld.i + lcd.i + lr + li; }
struct S { static inline int m = r; static const int k; static D sdm; }; const int S::k = r; D S::sdm; int us = *&S::k + S::m;
int cond = r ? r : 0; bool eq = &r == &arr[1]; bool lt = &r < &arr[1]; long diff = &r - arr; const char *str = &"ab"[r - 3]; double fl = r; const double cfl = r; int ice = __builtin_is_constant_evaluated() ? r : 9;
thread_local int tl = r; thread_local D tld; int g() { return tl + tld.i; }
struct E { const int *x; constexpr E(const int *y) : x(y) {} };
E e(&r);
E e2 = &r2;
int main() {
  int s = copy.n + cc.n + cs.n + list[0].n + mem + cmem + *pm + b.k + b.a.n + b2.k + c.a.n + c1.a.n;
  s += r2 + r3 + ra2.n + rm + y + d.i + utd->i + f() + us + cond + eq + diff + *str % 7 + int(fl) + ice;
  return s + g() + *e.x + *e2.x;
}
