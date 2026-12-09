// [temp.res.general]/6, [over.over]/1, /3, [expr.const]/18-20:
// taking the address of a consteval function template specialization inside
// an uninstantiated template definition is IFNDR ([temp.res.general]/6).
// Because kiln treats early-resolved template-ids as provisional and defers
// the immediate-function check in template definitions until instantiation
// (so retargetable template-ids in dependent contexts are not rejected
// prematurely), uninstantiated `t_unused` produces no diagnostic, whereas
// instantiating `t_used<int>()` diagnoses taking the address of the
// consteval specialization (clang diagnoses both eagerly at definition).
//@ std: c++20
//@ skip(clang): clang diagnoses &c<int> eagerly in the template definition; conforming IFNDR under [temp.res.general]/6
//@ expect: compile-fail
//@ strict-diags
//@ diag: 23:20 error "cannot take address of consteval function 'c<int>' outside of an immediate invocation"
//@ diag: 26:18 note "in instantiation of function template specialization 't_used<int>' requested here"
//@ diag: 17:33 note "declared here"
template<class T> consteval int c(T x) { return x; }
template<class T> void t_unused() {
  int (*p)(int) = &c<int>;
  (void)p;
}
template<class T> void t_used() {
  int (*p)(int) = &c<int>;
  (void)p;
}
void trigger() { t_used<int>(); }
