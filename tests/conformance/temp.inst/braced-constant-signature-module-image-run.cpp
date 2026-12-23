// [dcl.init.list]/7 through a module's declaration image
// (`-fkiln-bmi-image`): the importer forms the specializations the module
// formed before the constexpr functions their signatures call have bodies,
// and does not check the lists the module checked again; a specialization
// only the importer forms is checked (`h<int>`; the value of 200 does not
// fit, so the other `h` is called), and so is one whose failure is a
// substitution failure (`in2<int>`) (WP-5599, spec/modules.md §11.11).
//@ module: bcs=Inputs/braced-constant-signature.cppm
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
//@ expect: run
//@ std: c++20
import bcs;
int main() {
  if (r != 1 || g<int>(0) != 1 || g<char>(0) != 1) return 1;
  if (rh != 1 || h<char>(0) != 1 || h<int>(0) != 2) return 2;
  if (sizeof(*out<int>(0)) != 1 || sizeof(*ro) != 1) return 3;
  if (sizeof(*out2<int>(0)) != sizeof(int) || sizeof(*ro2) != sizeof(int)) return 5;
  if (rg != 50 || sizeof(*G<char>{}.p) != 50) return 4;
  return 0;
}
