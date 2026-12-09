// [expr.new]/2, [dcl.type.auto.deduct]/4, [temp.arg.general]/1:
// constrained placeholders in new-expressions check their type-constraint
// argument list as the concept-id with the deduced type first: at template
// definition time when the initializer is non-dependent (too many arguments,
// pack expansion for non-pack parameter), and at deduction / instantiation
// time otherwise (clang 22 reports the location at the placeholder keyword;
// clang 19 omits source locations for concept arity errors).
//@ std: c++20
//@ expect: compile-fail
//@ requires: clang>=22
//@ strict-diags
//@ diag: 27:29 error "too many template arguments for concept 'Same'"
//@ diag: 25:37 note "template is declared here"
//@ diag: 31:21 error "pack expansion used as argument for non-pack parameter of concept"
//@ diag: 25:26 note "template parameter is declared here"
//@ diag: 39:31 error "too many template arguments for concept 'Same'"
//@ diag: 25:37 note "template is declared here"
//@ diag: 35:28 error "too few template arguments for concept 'Same'"
//@ diag: 41:3 note "in instantiation of function template specialization 'bad_pack_inst<int>' requested here"
//@ diag: 25:37 note "template is declared here"
//@ diag: 35:28 error "too many template arguments for concept 'Same'"
//@ diag: 42:3 note "in instantiation of function template specialization 'bad_pack_inst<int, int, int>' requested here"
//@ diag: 25:37 note "template is declared here"

template <class T, class U> concept Same = __is_same(T, U);
template <class T> void bad_tmpl() {
  auto p = new Same<T, int> auto(1);
  (void)p;
}
template <class... Ts> void bad_pack_def() {
  auto p = new Same<Ts...> auto(1);
  (void)p;
}
template <class... Ts> void bad_pack_inst(auto x) {
  auto p = new Same<Ts...> auto(x);
  (void)p;
}
void use() {
  auto p = new Same<int, int> auto(1);
  (void)p;
  bad_pack_inst<>(1);
  bad_pack_inst<int, int>(1);
  bad_pack_inst<int>(1);
}
