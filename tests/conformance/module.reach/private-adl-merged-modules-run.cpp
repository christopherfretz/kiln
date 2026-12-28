// [module.global.frag], [basic.lookup.argdep]/4 (WP-5941). Import x
// first so its private fragment sees the header before z's global fragment.
//@ expect: run
//@ std: c++20
//@ module: x=Inputs/private-adl-merged-x.cppm
//@ module: z=Inputs/private-adl-merged-z.cppm
//@ stdout: 4
import x;
import z;
extern "C" int printf(const char *, ...);
int main() { printf("%d\n", zf()); }
