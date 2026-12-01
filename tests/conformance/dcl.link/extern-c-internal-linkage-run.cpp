// [dcl.link]/4-6: internal-linkage entities inside `extern "C"` have no
// C language linkage and do not participate in the TU-wide `extern "C"`
// redeclaration table, whether internal by `__attribute__((internal_linkage))`,
// `static`, or a `const` variable in a braced specification. Each namespace's
// entity is distinct and mangled as an internal name.
//@ expect: run
//@ strict-diags
//@ exit: 0
extern "C" {
  namespace A {
    __attribute__((internal_linkage)) int f() { return 1; }
    __attribute__((internal_linkage)) int v = 10;
    static int sf() { return 3; }
    static int sv = 30;
    const int cv = 50;
  }
  namespace B {
    __attribute__((internal_linkage)) int f() { return 2; }
    __attribute__((internal_linkage)) int v = 20;
    static int sf() { return 4; }
    static int sv = 40;
    const int cv = 60;
  }
}

namespace C { extern "C" int ext_v = 70; }
namespace D { extern "C" { __attribute__((internal_linkage)) int ext_v = 80; } }

namespace E { extern "C" { __attribute__((internal_linkage)) int ef() { return 5; } } }
namespace F { extern "C" int ef() { return 6; } }

extern "C" {
  namespace { __attribute__((internal_linkage)) int af() { return 7; } }
  namespace G { int af() { return 8; } }
}

int main() {
  int sum = A::f() + B::f() + A::v + B::v
          + A::sf() + B::sf() + A::sv + B::sv
          + A::cv + B::cv
          + C::ext_v + D::ext_v
          + E::ef() + F::ef()
          + af() + G::af();
  return sum == (1 + 2 + 10 + 20 + 3 + 4 + 30 + 40 + 50 + 60 + 70 + 80 + 5 + 6 + 7 + 8) ? 0 : 1;
}
