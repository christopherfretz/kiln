// [module.reach]/3, [over.match.viable]/2.3. Neither ADL nor qualified
// lookup can use a default argument added in a private module fragment.
// Clang 22 and 19 use it for ADL only (WP-5941).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang prints 5 2 52
//@ module: private_adl_default=Inputs/private-adl-default.cppm
//@ module: private_adl_default_user=Inputs/private-adl-default-user.cppm
//@ stdout: 2 2 22
import private_adl_default;
import private_adl_default_user;
extern "C" int printf(const char *, ...);
int main() {
  n::S s{seed};
  printf("%d %d %d\n", f(s, 0), n::f(s, 0), from_module());
}
