// [temp.expl.spec]/2, [module.interface] (WP-4056): two importing TUs
// instantiating `O<char>::mt<int>()` (class-scope explicit specialization of
// a member function template inside a class template) and `V<char>::I<int>`
// (dynamic class-scope explicit specialization) link cleanly with vague
// linkage. Clang 19 and 22 emit strong definitions in both importers and fail
// to link with duplicate symbols, so oracle comparison is disabled here.
//@ expect: run
//@ std: c++20
//@ oracle: none
//@ skip(clang): clang 19 and 22 emit strong definitions in both importers (multiple definitions at the link)
//@ module: csmfsl=Inputs/class-scope-member-fn-spec-link.cppm
//@ unit: Inputs/class-scope-member-fn-spec-link-user.cpp
//@ stdout: 29 29
import csmfsl;
extern "C" int printf(const char *, ...);
int csmfsl_other();

int csmfsl_here() {
  O<char> oc;
  V<char>::I<int> vc;
  return oc.mt<int>() + oc.mt<double>() + oc.mt<long>() + csmfsl_preinst.mt<int>() + vc.vf() +
         vc.mf();
}

int main() {
  int a = csmfsl_here();
  int b = csmfsl_other();
  printf("%d %d\n", a, b);
  return (a == 29 && b == 29) ? 0 : 1;
}
