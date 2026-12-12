// [class.member.lookup], [class.pre]/2, [namespace.udecl]/1, [class.qual]/2:
// lookup of `B` in `M` finds the injected-class-name of `M`'s base `B` as a
// member. It is not `M`'s own name, so [class.qual]/2 does not apply and
// `using M::B;` names the class `B`, not its constructors: `B` is then a
// type in the class (`B *`, `B{}`, `B::s`). A class template's base
// specialization works alike (`using Mid::TO;`), and `using M::M;` still
// inherits constructors. A base's member named `B` is hidden by the
// injected-class-name of the class `B` nearer the qualifier.
//@ expect: run
//@ stdout: 7 1 2 9 5
extern "C" int printf(const char *, ...);
struct B {
  int member = 3;
  static int s;
  using type = int;
};
int B::s = 4;
struct M : B {
  M() {}
  M(int v) { member = v; }
};
struct D : M {
  using M::B;
  B *p = nullptr;
  B b = B{};
  B::type t = 1;
  int f() { return B::s + b.member; }
};

template <class Derived, class T> struct TO {
  int to() { return 1; }
};
struct Mid : TO<Mid, int> {};
struct X : Mid {
  using Mid::TO;
  TO *q = nullptr;
  int g() { return TO::to(); }
};

// [class.qual]/2: `M` is the qualifier's own name: constructors.
struct E : M {
  using M::M;
};

// The injected-class-name `H` in `H` hides `A::H`.
struct A {
  int H;
};
struct H : A {
  int h = 2;
};
struct HM : H {};
struct HD : HM {
  using HM::H;
  H hv;
};

// A data member of the class itself may share the name.
struct DM : M {
  using M::B;
  int B = 5;
};

int main() {
  D d;
  X x;
  E e(9);
  HD hd;
  DM dm;
  printf("%d %d %d %d %d\n", d.f(), x.g(), hd.hv.h, e.member, dm.B);
  return d.p == nullptr && x.q == nullptr && d.t == 1 ? 0 : 1;
}
