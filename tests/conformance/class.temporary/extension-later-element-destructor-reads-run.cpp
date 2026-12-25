// [except.ctor]/2, [class.temporary]/6: members of a class whose destructor
// reads the temporary their reference member binds, and a later member that
// throws: each member is destroyed before its temporary, in reverse order of
// construction. (clang 19 and 22 leak the temporaries:
// docs/status/deviations.md.)
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 19 and 22 never destroy the temporary
//@ skip(gcc): GCC 16 destroys a temporary before the object in some forms
//@ stdout: R1 ~1 ~10 caught |
//@ stdout: - ~20 R1 ~1 ~10 |
//@ stdout: R2 ~2 R1 ~1 ~10 caught |
//@ stdout: - ~20 R2 R1 ~2 ~1 ~10 |
//@ stdout: R1 ~1 ~10 caught |
//@ stdout: - ~20 R1 ~1 ~10 |
//@ stdout: R1 ~1 ~3 ~10 caught |
//@ stdout: - ~20 R1 ~3 ~1 ~10 |
//@ stdout: R1 ~1 ~10 caught |
//@ stdout: - ~20 R1 ~1 ~10 |
//@ stdout: R1 ~1 ~10 caught |
//@ stdout: - ~20 R1 ~1 ~10 |
//@ stdout: R2 ~2 R1 ~10 caught |
//@ stdout: - ~20 R2 R1 ~2 ~1 ~10 |
//@ stdout: R3 ~3 R2 R1 ~10 caught |
//@ stdout: - ~20 R4 R3 R2 R1 ~4 ~3 ~2 ~1 ~10 |
//@ stdout: ~2 ~10 caught |
//@ stdout: - ~20 ~2 ~1 ~10 |
//@ stdout: ~2 ~10 caught |
//@ stdout: - ~20 ~2 ~1 ~10 |
extern "C" int printf(const char *, ...);
struct Y {
  int v;
  Y(int v) : v(v) {}
  ~Y() {
    printf("~%d ", v);
    v = -1;
  }
};
Y mk(int i) { return Y(i); }
int th(int i) { if (i) throw i; return 0; }
struct R {
  const Y &r;
  ~R() { printf("R%d ", r.v); }
};
struct One { R a; int k; };
struct Nest { R a; int k; };
struct A { const Y &r; };
struct AI { A a; int k; };
struct Two { R a; R b; int k; };
struct Deep { One a; int k; };
struct Own { Y y; R a; int k; };
#define T(...)                                                                 \
  for (int i = 1; i >= 0; --i) {                                               \
    try {                                                                      \
      Y a(10);                                                                 \
      __VA_ARGS__;                                                             \
      Y b(20);                                                                 \
      printf("- ");                                                            \
    } catch (int) { printf("caught "); }                                       \
    printf("|\n");                                                             \
  }
int main() {
  T(One x{{mk(1)}, th(i)})
  T(Two x{{mk(1)}, {mk(2)}, th(i)})
  T(Deep x{{{mk(1)}, 1}, th(i)})
  T(Own x{mk(3), {mk(1)}, th(i)})
  T(const One &x = One{{mk(1)}, th(i)})
  T(auto x = [q = R{mk(1)}, n = th(i)] {})
  // The unfinished element of an array is such a class; the temporary of a
  // finished one is leaked (WP-6592).
  T(Nest x[2]{{{mk(1)}, 1}, {{mk(2)}, th(i)}})
  T(Two x[2]{{{mk(1)}, {mk(2)}, 1}, {{mk(3)}, {(th(i), mk(4))}, 2}})
  T(AI x[2]{{{mk(1)}, 1}, {{mk(2)}, th(i)}})
  T(AI x[]({{mk(1)}, 1}, {{mk(2)}, th(i)}))
}
