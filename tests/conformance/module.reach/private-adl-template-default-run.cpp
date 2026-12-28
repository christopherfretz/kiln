// [module.reach]/3, [over.match.viable]/2.3 (WP-5941). The third answer
// pins the open template ADL case (WP-6857). The fourth is the qualified
// call in a template, which does not use the private default.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 22 and 19 print 5 2 5 2
//@ module: private_adl_default=Inputs/private-adl-default.cppm
//@ stdout: 2 2 5 2
import private_adl_default;
extern "C" int printf(const char *, ...);
template <class T> int adl(T s) { return f(s, 0); }
template <class T> int qual(T s) { return n::f(s, 0); }
int main() {
  n::S s{1};
  printf("%d %d %d %d\n", f(s, 0), n::f(s, 0), adl(s), qual(s));
}
