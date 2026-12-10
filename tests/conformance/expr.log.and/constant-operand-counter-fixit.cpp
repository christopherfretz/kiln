// [expr.log.and], [cpp.predefined] (WP-4976): `-Wconstant-logical-operand`
// on `x && __COUNTER__` and `x && NEXT` warns as clang 19 and 22 do. This
// case checks the diagnostics only; the removal fix-its (mapped through
// `editable_range_raw`, skipping rule 6's volatile refusal) are checked in
// the kiln_driver test `fixits_over_counter_like_clang` (spec/sema.md §7.10.1).
//@ strict-diags
//@ diag: 18:12 warning "use of logical '&&' with constant operand"
//@ diag: 18:12 note "use '&' for a bitwise operation"
//@ diag: 18:12 note "remove constant to silence this warning"
//@ diag: 21:12 warning "use of logical '&&' with constant operand"
//@ diag: 21:12 note "use '&' for a bitwise operation"
//@ diag: 21:12 note "remove constant to silence this warning"
#define NEXT __COUNTER__
int f(int x) {
  (void)__COUNTER__;
  (void)__COUNTER__;
  // Non-zero constant (2) triggers -Wconstant-logical-operand.
  return x && __COUNTER__;
}
int g(int x) {
  return x && NEXT;
}
