// [temp.expl.spec]/2, [class.mfct]/1, [module.interface] (WP-4056):
// importer of a named module calling members of instantiated class-scope
// explicit specializations (`linkonce_odr`), explicit instantiation definition
// (`declare`), non-inline explicit specializations (`declare`), and inline
// explicit specializations (`linkonce_odr`).
//@ module: mod_css=Inputs/mod_class_scope_spec.cppm
import mod_css;

int use_all() {
  int r = 0;
  O<char>::I<int> oi;
  O<char>::I<int>::J<double> oij;
  r += oi.k() + oi.ki() + oi.tm<int>() + oij.nested_k();
  E<char>::I<int> ei;
  r += ei.k();
  S<int> si;
  S<long> sl;
  r += si.f() + si.g() + sl.f();
  C<int> ci;
  r += ci.in_class() + ci.in_class_inline() + ci.out_of_line();
  r += ft<int>() + ft<double>() + ft<long>();
  A a;
  A::MC<int> amci;
  A::MC<long> amcl;
  r += a.mt<int>() + a.mt<double>() + a.mt<long>() + amci.f() + amci.fi() + amcl.f();
  return r;
}
