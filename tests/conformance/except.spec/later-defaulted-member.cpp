// [except.spec]/13, [class.inhctor.init]: the local and instantiated
// local defaulted constructors following Risky must also be resolved.
// The driver test inspects LInner and TInner in the final AST.
//@ std: c++20
//@ expect: compile-ok
struct Root { explicit Root(int) noexcept {} };
struct Risky { Risky() noexcept(false) {} };

void local_defaulted() {
  struct LInner { LInner() = default; int x; };
  struct M { M() = default; Risky r; LInner i; };
  struct D : Root { using Root::Root; M m; };
  static_assert(!noexcept(D(1)));
}

template<class T> void template_defaulted() {
  struct TInner { TInner() = default; T x; };
  struct M { M() = default; Risky r; TInner i; };
  struct D : Root { using Root::Root; M m; };
  static_assert(!noexcept(D(1)));
}
template void template_defaulted<int>();
