// [expr.prim.lambda.capture]/3, [basic.def.odr]/10: a lambda in the declarator
// of a generic lambda names a local variable of the enclosing function. The
// outer lambda does not capture it, so it is not odr-usable there, whatever
// the inner capture is (WP-5697).
//@ std: c++20
//@ expect: compile-fail
int h() {
  int v = 3;
  return []<class X>(X) -> decltype([=](auto) { return v; }(1)) { return 5; }(1);
}
int main() { return h() - 5; }
