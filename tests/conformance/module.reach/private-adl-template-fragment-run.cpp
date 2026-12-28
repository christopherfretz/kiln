// [module.reach]/3 (WP-5941). An exact match declared only in another
// unit's private fragment cannot displace the exported overload.
//@ expect: run
//@ xfail(kiln): WP-6857, the template call selects the private overload and prints 2 1
//@ std: c++20
//@ module: private_adl_fragment=Inputs/private-adl-fragment.cppm
//@ stdout: 2 2
import private_adl_fragment;
extern "C" int printf(const char *, ...);
template <class T> int adl(T s) { return f(s, 0); }
int main() {
  n::S s{1};
  printf("%d %d\n", f(s, 0), adl(s));
}
