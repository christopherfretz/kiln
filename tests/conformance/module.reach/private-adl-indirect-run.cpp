// [basic.lookup.argdep]/4, [module.reach]/3. The associated module is
// reachable through a non-exported import. ADL still finds its exported
// functions, without the private fragment's default argument (WP-5941).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang uses the private default and prints 5
//@ module: private_adl_default=Inputs/private-adl-default.cppm
//@ module: private_adl_indirect=Inputs/private-adl-indirect.cppm
//@ stdout: 2
import private_adl_indirect;
extern "C" int printf(const char *, ...);
int main() { printf("%d\n", f(make(), 0)); }
