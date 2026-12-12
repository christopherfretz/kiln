// WP-5133 odr-use matrix, M01 (used twin): [basic.def.odr]/4: a function named by a potentially-evaluated expression.
// Spec: spec/ast.md §29.6; the use of each entity the row names is recorded. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m01-named-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
namespace n { struct T {}; void adl(T) {} }
void f1() {}
void f2() {}
void f3() {}
int ov(int) { return 0; }
int ov(long) { return 0; } // not selected: not-used
struct E { bool operator==(const E &) const { return true; } };
unsigned long long operator""_k(unsigned long long v) { return v; }
struct B { explicit operator bool() const { return true; } };
void (*fp)() = f2;
void (&fr)() = f3;
int user() {
  f1();
  n::T t;
  adl(t);
  E a, b;
  bool ne = a != b; // rewritten to !(a == b)
  auto k = 3_k;
  B c;
  if (c) {}
  return ov(1) + ne + int(k);
}
