// WP-4802 across a native module declaration image (`-fkiln-bmi-image`,
// `COLD_USING_OWNER`): unqualified non-dependent base members (data member,
// overloaded member function, member function template, and virtual-base
// dominance / dynamic dispatch) stay bound to the non-dependent base after
// BMI round-trip.
//@ module: nondep_base_bound_mod=Inputs/nondep-base-bound.cppm
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
//@ expect: run
//@ std: c++20
//@ stdout: 11 9 100 100
import nondep_base_bound_mod;
extern "C" int printf(const char *, ...);

struct Conflict {
  int field = 99;
  int ov(int) { return 99; }
  template <class U> int tmpl(U) { return 99; }
};

struct VConflict : virtual MVBase {
  int field = 99;
  int ov(int) { return 99; }
  int vf() override { return 70; }
};

int main() {
  MSmall<Conflict> s;
  MVSmall<VConflict> vs;
  printf("%d %d %d %d\n", s.u(), s.gen_lam(), vs.u(), vs.gen_lam());
}
