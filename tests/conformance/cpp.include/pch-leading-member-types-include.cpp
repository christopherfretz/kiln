// WP-4212: rebuild the header's out-of-line leading types before the
// consumer instantiates their definitions. --pch-diff snapshots this include.
//@ written-refs: pch-leading-member-types.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
#include "Inputs/leading_member_types.h"
struct Input { static constexpr int value = 1; };
int run() {
  Derived<Input> instance;
  return instance.get() + instance.make().value + instance.value + instance.expression();
}
void use_relinked() {
  Relink<Input>::by_alias();
  Relink<Input>::by_member();
}
