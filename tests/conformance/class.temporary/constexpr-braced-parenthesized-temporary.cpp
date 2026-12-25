// [expr.const], [class.temporary]/4: `C{(C{})}` is one object also in a
// constant expression, where destroying it twice would delete its pointer
// twice and an unwanted copy would show in the value. In a dependent and in
// a non-dependent expression, for a class with a `consteval` constructor and
// as a template argument (WP-6087).
//@ expect: compile-ok
//@ std: c++20
struct Owner {
  int *p;
  constexpr Owner(int v = 1) : p(new int(v)) {}
  constexpr Owner(const Owner &o) : p(new int(*o.p + 100)) {}
  constexpr ~Owner() { delete p; }
};
constexpr int byv(Owner o) { return *o.p; }
template <class T> constexpr int all(bool k) {
  T a = T{(T{1})}; T b = T{T{2}}; T c{T{((T{3}))}}; T d = T{(k ? T{4} : T{5})}; T e = T{(void(), T{6})};
  const T &r = T{(T{7})}; T &&s = T{T{8}};
  T f[2] = {T{(T{9})}, T{T{10}}};
  T *n = new T{T{(T{11})}}; int nv = *n->p; delete n;
  return *a.p + *b.p + *c.p + *d.p + *e.p + *r.p + *s.p + *f[0].p + *f[1].p + nv + byv(T{(T{12})}) + *T{(T{13})}.p;
}
static_assert(all<Owner>(true) == 1 + 2 + 3 + 4 + 6 + 7 + 8 + 9 + 10 + 11 + 12 + 13);
static_assert(*Owner{(Owner{5})}.p == 5);
static_assert(*Owner{Owner{5}}.p == 5);
struct Imm { int v; consteval Imm(int x) : v(x) {} constexpr Imm(const Imm &o) : v(o.v + 50) {} constexpr ~Imm() {} };
constexpr int im() { Imm a = Imm{(Imm{3})}; return a.v + Imm{Imm{4}}.v; }
static_assert(im() == 7);
struct K { int v; constexpr K(int x) : v(x) {} constexpr K(const K &o) : v(o.v + 50) {} };
constexpr K k1 = K{K{3}}; constexpr K k2{K{(K{4})}}; static_assert(k1.v == 3 && k2.v == 4);
template <K V> constexpr int nt = V.v; static_assert(nt<K{K{9}}> == 9 && nt<K{(K{9})}> == 9);
constinit K ci = K{(K{8})};
