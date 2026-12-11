// spec-member-defaults-module-run.cpp through the module's declaration
// image (`-fkiln-bmi-image`; a run test builds two-step): the importer
// instantiates the specializations with their records, before the
// bodies bring the pattern's defaults, and defers each default as
// pending until then (spec/modules.md §11.11, WP-5040).
//@ module: smdr=Inputs/spec-member-defaults.cppm
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
//@ expect: run
//@ std: c++20
import smdr;
int main() {
  G<int> a;
  C c1(2);
  int got = G<int>::g() + G<int>::o() + a.v + a() + G<int>::h(1) + G<int>::d() +
            G<int>::N::n() + D<int>::b() + c1.v + module_use();
  return got == 3 + 1 + 4 + 5 + 5 + 7 + 11 + 13 + 19 + (4 + 3) ? 0 : 1;
}
