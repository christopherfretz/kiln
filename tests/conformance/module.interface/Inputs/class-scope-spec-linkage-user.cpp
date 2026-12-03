// Second importer of `cssl` (class-scope-spec-linkage-run.cpp): instantiates
// and calls the same specializations as the primary translation unit so any
// wrong strong emission collides with a duplicate-symbol link error, and any
// missing module-unit definition fails with an undefined reference.
import cssl;

int cssl_other() {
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
