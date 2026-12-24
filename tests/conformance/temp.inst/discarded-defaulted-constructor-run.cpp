// [stmt.if]/2, [dcl.fct.def.default]/3 (WP-5852): a default constructor that
// is defaulted in a class template and not constexpr (before C++20 a member
// stays uninitialized) is not defined for a use in a discarded statement, no
// more than an implicit one. So its default member initializers start nothing
// there from clang 22 on, and variables that later uses need start in the
// order of those uses, as in clang. Clang 19 starts what the implicit
// exception specification reads; a written one reads nothing.
//@ expect: run
//@ std: c++17
extern "C" int printf(const char *, ...);
int order[16];
int count = 0;
int start(int n) {
  order[count++] = n;
  return n;
}
template <int N> struct X { static int m; };
template <int N> int X<N>::m = start(N);
struct F {
  int *p;
  template <int N> F(X<N>) : p(&X<N>::m) {}
};
template <int N> struct Implicit { F f = X<N>(); int z; };
template <int N> struct Defaulted { F f = X<N>(); int z; Defaulted() = default; };
template <int N> struct NoThrow { F f = X<N>(); int z; NoThrow() noexcept = default; };
template <int N> struct Member { Defaulted<N> d; };
template <int N> struct Derived : Defaulted<N> {
  Derived() = default;
};
inline void discarded() {
  if constexpr (false) {
    Implicit<1> a;
    Defaulted<2> b;
    NoThrow<3> c;
    Defaulted<4>();
    new Defaulted<5>;
    Defaulted<6> d;
    Implicit<7> e;
    Member<8> g;
    Derived<9> h;
  }
}
int later() {
  NoThrow<3> c;
  Implicit<1> a;
  Defaulted<2> b;
  return *a.f.p + *b.f.p + *c.f.p;
}
int main() {
  constexpr int at22[] = {3, 1, 2}, at19[] = {1, 2, 4, 5, 6, 7, 8, 9, 3};
  constexpr bool is22 = __clang_major__ >= 22;
  int n = is22 ? 3 : 9;
  int bad = count != n;
  for (int i = 0; i < n; ++i) bad |= order[i] != (is22 ? at22 : at19)[i];
  if (bad)
    for (int i = 0; i < count; ++i) printf("%d ", order[i]);
  return bad;
}
