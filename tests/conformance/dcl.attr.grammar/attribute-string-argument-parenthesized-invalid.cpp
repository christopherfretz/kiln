// [dcl.attr.grammar]/4 (GNU extension): inside the parentheses around a
// string-literal attribute argument anything but a string literal is
// still "expected string literal as argument of 'x' attribute" at that
// token, without parsing it (no undeclared `x`), then the missing `)` of
// the innermost parentheses is "expected ')'" there; the attribute is
// dropped (clang `ParseUnevaluatedStringInAttribute`, spec/parse.md §6.2
// "String-literal arguments", WP-3844). Verified against clang 19 and 22.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 16:48 error "expected string literal as argument of 'diagnose_if' attribute"
//@ diag: 16:48 error "expected ')'"
//@ diag: 16:47 note "to match this '('"
//@ diag: 17:15 error "expected string literal as argument of 'deprecated' attribute"
//@ diag: 17:15 error "expected ')'"
//@ diag: 17:14 note "to match this '('"
void f1(int n) __attribute__((diagnose_if(n, ((1)), "warning")));
[[deprecated((x))]] void f2();
void f3() __attribute__((section(((".s") ))));

int main() {
  f1(0);
  f2();
  f3();
}
