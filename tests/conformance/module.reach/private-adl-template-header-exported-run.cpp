// [module.reach]/3, [over.match.viable]/2.3 (WP-5941). Instantiating
// a template cannot make another unit's private default reachable.
//@ expect: run
//@ std: c++20
//@ skip(clang): Clang uses the private default in argument-dependent lookup
//@ module: private_adl_header=Inputs/private-adl-header.cppm
//@ module: private_adl_header_templates=Inputs/private-adl-header-templates.cppm
//@ stdout: 2 2 2 2
#include "Inputs/private-adl.h"
import private_adl_header;
import private_adl_header_templates;
extern "C" int printf(const char *, ...);
int main() {
  n::S s{1};
  printf("%d %d %d %d\n", f(s, 0), n::f(s, 0), adl(s), qual(s));
}
