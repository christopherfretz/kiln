// [basic.stc.static]/2 (WP-5909): the variables of a header unit that only
// their default member initializers start are started by the importer.
//@ expect: run
//@ std: c++20
//@ header-unit: "Inputs/unused-default-member-init.h"
//@ args: -Wno-experimental-header-units
import "Inputs/unused-default-member-init.h";
int count[4];
int start(int i) { return ++count[i]; }
template struct T1<int>;
int main() {
  for (int c : count)
    if (c != 1)
      return 1;
  return 0;
}
