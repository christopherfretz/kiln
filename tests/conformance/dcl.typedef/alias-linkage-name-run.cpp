// [dcl.typedef]/9 (WP-4237): an alias-declaration `using L = struct { ... };`
// or `using E = enum { ... };` gives an unnamed class or enumeration a name
// for linkage purposes (external linkage at namespace/class scope, identical
// to `typedef`), and local alias-named classes/enums inside member functions
// of class templates and member function templates instantiate without ICE.
//@ expect: run
//@ std: c++20
//@ args: %{test_dir}/Inputs/alias-linkage-name-defs.cpp
//@ stdout: ns 42 42 51 20 300 12 12
//@ stdout: tmpl 14 9 54 11 12 16
#include "Inputs/alias-linkage-name.h"

extern "C" int printf(const char *, ...);

template <class U> int consume_g(U u) { return u.g(); }
template <class U> int take_enum(U e) { return static_cast<int>(e); }

// Member function and member function template of a class template containing
// local alias-named unnamed classes, enums, pointer-to-unnamed, and named tags.
template <class T> struct CT {
  int mf() {
    using Local = struct {
      T g() { return static_cast<T>(5); }
    };
    using LocalE = enum { le = 1 };
    return Local{}.g() + consume_g(Local{}) + take_enum(LocalE::le);
  }
  template <class U> int mft() {
    using Local = struct {
      U g() { return static_cast<U>(6); }
    };
    return Local{}.g() + consume_g(Local{});
  }
  int mf_nested_and_other() {
    using P = struct {
      int g() { return 2; }
    } *;
    using Named = struct SLocal {
      int g() { return 3; }
    };
    using OuterL = struct {
      int g() {
        using InnerL = struct {
          int h() { return 10; }
        };
        return InnerL{}.h();
      }
    };
    P p = nullptr;
    return (p ? p->g() : 0) + Named{}.g() + SLocal{}.g() + OuterL{}.g();
  }
};

int main() {
  L l{41};
  Outer::M m{10};
  U u;
  u.i = 7;
  printf("ns %d %d %d %d %d %d %d\n", l.g(), L::s(), take_l2(l), take_e(E::k_B),
         take_ef(EF::k_F), take_u(u), m.g());

  S<false>::Rec rec{4};
  S<false>::Un un;
  un.i = 5;
  S<false>::In<3>::IR ir{4};
  CT<int> ct;
  printf("tmpl %d %d %d %d %d %d\n", S<false>::f(S<false>::k_Backward),
         S<false>::g(&rec, &un), S<false>::In<3>::h(S<false>::In<3>::i_A, &ir),
         ct.mf(), ct.mft<int>(), ct.mf_nested_and_other());
}
