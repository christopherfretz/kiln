// `TemplateTables::dependent_using_owner` carried through a native module
// declaration image (`-fkiln-bmi-image`, `COLD_USING_OWNER`, WP-4773):
// unqualified lookup inside a nested member class template with a dependent
// base binds to the enclosing class's `using`-declaration after BMI round-trip.
//@ module: enclosing_using_owner_mod=Inputs/enclosing-using-owner.cppm
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
//@ expect: run
//@ std: c++20
//@ stdout: 6 6 60 61
import enclosing_using_owner_mod;
extern "C" int printf(const char *, ...);

template <class A, class B> struct same {
  static constexpr bool v = false;
};
template <class A> struct same<A, A> {
  static constexpr bool v = true;
};

struct Base {
  enum { V = 6 };
  template <class Z> static constexpr int ft(Z) { return 60; }
};
struct Other {
  enum { V = 9 };
  template <class Z> static constexpr int ft(Z) { return 90; }
};

static_assert(same<OEnum<Base>::N<Other>::I<int>, P<int, 6>>::v);

int main() {
  printf("%d %d %d %d\n",
         OEnum<Base>::N<Other>::D<int>::val,
         OEnum<Base>::N<Other>::f(),
         OFT<Base>::N<Other>::f1(),
         OFT<Base>::N<Other>::f2());
}
