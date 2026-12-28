// [basic.lookup.argdep]/4, [module.reach]/3. The header owns the
// argument types. Both importers find the exported declarations even
// though the definitions are in the private module fragment (WP-5941).
//@ expect: run
//@ std: c++20
//@ module: private_adl=Inputs/private-adl.cppm
//@ module: private_adl_user=Inputs/private-adl-user.cppm
//@ stdout: 7 1 40 7140
#include "Inputs/private-adl.h"
import private_adl;
import private_adl_user;
extern "C" int printf(const char *, ...);
int main() {
  n::S s{7};
  printf("%d %d %d %d\n", f(s), g(s, 0), n::a | n::b, from_module());
}
