// [basic.start.dynamic], spec/modules.md §7 (WP-4143):
// header units have no object file of their own, so each directly importing
// translation unit emits and initializes its own copy of the header unit's
// internal-linkage variables (static, anonymous namespace, const), while an
// inline variable initializes once across all importers via its comdat guard.
//@ expect: run
//@ std: c++20
//@ args: -Wno-experimental-header-units
//@ header-unit: "Inputs/ivhu.h"
//@ unit: Inputs/ivhu-user.cpp
//@ stdout: s 2 a 2 c 2 i 1 val 1
import "Inputs/ivhu.h";
extern "C" int printf(const char *, ...);
int hu_user_val();

int main() {
  printf("s %d a %d c %d i %d val %d\n", hu_counter(0), hu_counter(1), hu_counter(2),
         hu_counter(3), hu_user_val());
}
