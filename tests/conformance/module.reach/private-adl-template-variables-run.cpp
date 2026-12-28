// [module.private.frag], [temp.point] (WP-5941). The static member and
// variable template both select the exact match in their private fragment.
//@ expect: run
//@ std: c++20
//@ module: private_adl_variables=Inputs/private-adl-variables.cppm
//@ stdout: 1 1
import private_adl_variables;
extern "C" int printf(const char *, ...);
int main() { printf("%d %d\n", local(0), local(1)); }
