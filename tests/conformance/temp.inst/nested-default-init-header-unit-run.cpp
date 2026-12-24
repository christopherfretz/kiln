// [temp.inst]/11 (WP-5852): nested-default-init-starts-run.cpp with the
// initializers in a header unit; an inner one used here again.
//@ expect: run
//@ std: c++20
//@ header-unit: "Inputs/nested-default-init.h"
//@ strict-diags
//@ args: -Wno-experimental-header-units
import "Inputs/nested-default-init.h";
int again() {
  G<Id<6>> z{};
  return *z.f.p + gd(Id<7>());
}
int main() {
  int bad = 0;
  for (int i = 1; i <= 7; ++i)
    if (count[i] != 1) {
      printf("%d started %d times\n", i, count[i]);
      bad = 1;
    }
  return bad || again() != 2;
}
