// [intro.execution]/3-5, [basic.def.odr]/3, [expr.prim.lambda.capture]/7:
// a bound in a type-id or declarator, a noexcept-specifier and a template
// argument are full-expressions of their own, not subexpressions of the
// unevaluated operand they are written in, so a variable or `this` named
// there is captured; the operand itself captures nothing (WP-5599).
//@ expect: compile-ok
//@ std: c++20
template <int> struct TA {};
void h() {
  const int n = 5;
  // Not captured: named in the operand itself.
  auto o1 = [=] { return sizeof(0 && &n); };
  auto o2 = [=] { return sizeof(int{n}); };
  auto o3 = [=] { return sizeof(new int[(0 && &n) + 1]); };
  static_assert(sizeof(o1) == 1 && sizeof(o2) == 1 && sizeof(o3) == 1);
  // Captured: named in a constant-expression in the operand.
  auto c1 = [=] { return sizeof(static_cast<int (*)[(0 && &n) + 1]>(nullptr)); };
  auto c2 = [=] { return sizeof(int[(0 && &n) + 1]); };
  auto c3 = [=] { return alignof(int[(0 && &n) + 1]); };
  auto c4 = [=] { return noexcept(static_cast<int (*)[(0 && &n) + 1]>(nullptr)); };
  auto c5 = [=] { decltype(static_cast<int (*)[(0 && &n) + 1]>(nullptr)) p; return p; };
  auto c6 = [=] { return sizeof(static_cast<void (*)(int (&)[(0 && &n) + 1])>(nullptr)); };
  auto c7 = [=] { return sizeof(static_cast<void (*)() noexcept(0 && &n)>(nullptr)); };
  auto c8 = [=] { return sizeof(TA<(0 && &n)>); };
  static_assert(sizeof(c1) == 4 && sizeof(c2) == 4 && sizeof(c3) == 4 && sizeof(c4) == 4);
  static_assert(sizeof(c5) == 4 && sizeof(c6) == 4 && sizeof(c7) == 4 && sizeof(c8) == 4);
}
void vla(int n) {
  auto a = [=] { return sizeof(static_cast<int (*)[n]>(nullptr)); };
  static_assert(sizeof(a) == 4);
}
void g() {
  const int n = 5;
  auto a = [=](auto) { return sizeof(static_cast<int (*)[(0 && &n) + 1]>(nullptr)); };
  static_assert(sizeof(a) == 4);
}
template <class T> void t() {
  const int n = 5;
  auto b = [=] { return sizeof(static_cast<T (*)[(0 && &n) + sizeof(T)]>(nullptr)); };
  auto c = [=](auto x) { return sizeof(static_cast<T (*)[(0 && &n) + sizeof(x)]>(nullptr)); };
  static_assert(sizeof(b) == 4 && sizeof(c) == 4);
}
template void t<int>();
struct S {
  static constexpr int k(const S *) { return 1; }
  int m;
  void h() {
    auto a = [=, this] { return sizeof(static_cast<int (*)[(0 && this) + 1]>(nullptr)); };
    static_assert(sizeof(a) == sizeof(this));
  }
};
// A constraint is an unevaluated operand ([temp.pre]/9).
void q() {
  const int n = 5;
  auto a = [=] { return requires { requires bool((0 && &n) || true); }; };
  static_assert(sizeof(a) == 1);
}
