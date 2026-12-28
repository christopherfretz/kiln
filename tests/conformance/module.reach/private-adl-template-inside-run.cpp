// [module.private.frag] (WP-5941). The template in the private
// fragment sees the exact match declared there in its own unit.
//@ expect: run
//@ std: c++20
//@ module: private_adl_fragment=Inputs/private-adl-fragment.cppm
//@ stdout: 1
import private_adl_fragment;
extern "C" int printf(const char *, ...);
int main() { printf("%d\n", local()); }
