// [temp.expl.spec]/2, [class.mfct]/1, [module.interface] (WP-4056):
// two separate translation units importing a named module and calling member
// functions of instantiated class-scope explicit specializations, non-inline
// and inline explicit specializations, and class-scope explicit
// specializations inside a non-template module class link cleanly and produce
// the expected results.
//@ expect: run
//@ std: c++20
//@ module: cssl=Inputs/class-scope-spec-linkage.cppm
//@ unit: Inputs/class-scope-spec-linkage-user.cpp
//@ stdout: 697 697
import cssl;
extern "C" int printf(const char *, ...);
int cssl_other();

int cssl_here() {
  int r = 0;
  O<char>::I<int> oc;
  O<long>::I<int> ol;
  O<char>::I<int>::J<double> oj;
  r += oc.k() + oc.ki() + oc.tm<int>() + oj.nested_k();
  r += ol.k() + cssl_preinst.k();
  E<char>::I<int> ec;
  r += ec.k();

  S<int> si;
  S<long> sl;
  r += si.f() + si.g() + si.h() + sl.f() + sl.h();

  C<int> ci;
  r += ci.in_class() + ci.in_class_inline() + ci.out_of_line() + ci.out_of_line_inline();

  r += ft<int>() + ft<double>() + ft<long>();

  A a;
  A::MC<int> amci;
  A::MC<long> amcl;
  r += a.mt<int>() + a.mt<double>() + a.mt<long>();
  r += amci.f() + amci.fi() + amcl.f();
  return r;
}

int main() {
  int a = cssl_here();
  int b = cssl_other();
  printf("%d %d\n", a, b);
  return (a == 697 && b == 697) ? 0 : 1;
}
