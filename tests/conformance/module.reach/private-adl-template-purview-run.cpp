// [module.private.frag], [temp.point] (WP-5941). The variable template
// precedes the private fragment, but only the fragment uses it.
//@ expect: run
//@ std: c++20
//@ module: private_adl_purview=Inputs/private-adl-purview.cppm
//@ stdout: 1
import private_adl_purview;
extern "C" int printf(const char *, ...);
int main() { printf("%d\n", local()); }
