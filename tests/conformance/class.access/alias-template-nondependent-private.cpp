// [class.access]/1, [class.access]/4, [temp.alias]: non-dependent private
// member names in a namespace-scope alias template's template-head or type-id
// are access-checked in the enclosing context (while delayed deprecation
// diagnostics on alias templates are still discarded). Clang 19/22 drop
// delayed access checks along with delayed deprecations in its uncompleted
// `ParsingTemplateParams` pool (docs/status/deviations.md, row 30, WP-4890);
// kiln enforces standard access checking.
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang 19/22 drop delayed access checks on namespace-scope alias templates
//@ diag: 25:33 error "'T' is a private member of 'P'"
//@ diag: 22:15 note "implicitly declared private here"
//@ diag: 26:23 error "'T' is a private member of 'P'"
//@ diag: 22:15 note "implicitly declared private here"
//@ diag: 27:21 error "'N' is a private member of 'P'"
//@ diag: 22:35 note "implicitly declared private here"
//@ diag: 28:33 error "'Q' is a private member of 'P'"
//@ diag: 22:65 note "implicitly declared private here"
//@ diag: 29:33 error "'DT' is a private member of 'P'"
//@ diag: 23:30 note "implicitly declared private here"
class P {
  typedef int T; static const int N = 1; template<class> struct Q {};
  [[deprecated]] typedef int DT;
};
template<class U> using A1 = P::T;
template<class U = P::T> using A2 = U;
template<int I = P::N> using A3 = int;
template<class U> using A4 = P::Q<U>;
template<class U> using A5 = P::DT;
A1<int> a1; A2<> a2; A3<> a3; A4<int> a4; A5<int> a5;
