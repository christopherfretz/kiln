// [module.private.frag], [basic.lookup.argdep]/4 (WP-5941). Importing
// the module must preserve the private template's only candidate.
//@ expect: run
//@ std: c++20
//@ module: private_adl_function=Inputs/private-adl-function.cppm
//@ stdout: 1
import private_adl_function;
extern "C" int printf(const char *, ...);
int main() { printf("%d\n", local()); }
