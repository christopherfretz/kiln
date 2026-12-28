// [module.context] (WP-5941). ADL in the instantiation finds both
// an exported function and a reachable function in the interface.
//@ expect: run
//@ std: c++20
//@ skip(clang): Clang does not find the non-exported function in this call
//@ module: private_adl_reachable=Inputs/private-adl-reachable.cppm
//@ stdout: 3 4
import private_adl_reachable;
extern "C" int printf(const char *, ...);
template <class T> void run(T s) { printf("%d %d\n", visible(s), reachable(s)); }
int main() { run(n::S{}); }
