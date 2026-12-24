// [expr.const], [basic.life]: reading the temporary a reference
// init-capture binds after its lifetime stays an error: the closure
// outlived the variable that extended it, was allocated by `new`, or was a
// temporary. A closure of automatic storage duration that refers to its
// automatic temporary is no constant, and neither is one whose temporary
// has a non-trivial destructor.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 50:30 warning "returning address of local temporary object"
//@ diag: 50:26 note "captured by reference via initialization of lambda capture 'z'"
//@ diag: 54:28 warning "temporary bound to reference member of allocated object will be destroyed at the end of the full-expression"
//@ diag: 54:24 note "captured by reference via initialization of lambda capture 'z'"
//@ diag: 63:15 error "constexpr variable 'a' must be initialized by a constant expression"
//@ diag: 44:59 note "read of temporary whose lifetime has ended"
//@ diag: 47:10 note "in call to 'h().operator()()'"
//@ diag: 63:19 note "in call to 'copied()'"
//@ diag: 44:43 note "temporary created here"
//@ diag: 64:15 error "constexpr variable 'b' must be initialized by a constant expression"
//@ diag: 50:69 note "read of temporary whose lifetime has ended"
//@ diag: 51:10 note "in call to 'h().operator()()'"
//@ diag: 64:19 note "in call to 'returned()'"
//@ diag: 50:53 note "temporary created here"
//@ diag: 65:15 error "constexpr variable 'c' must be initialized by a constant expression"
//@ diag: 54:67 note "read of object outside its lifetime is not allowed in a constant expression"
//@ diag: 55:11 note "in call to '(*l).operator()()'"
//@ diag: 65:19 note "in call to 'allocated()'"
//@ diag: 66:15 error "constexpr variable 'd' must be initialized by a constant expression"
//@ diag: 60:55 note "read of object outside its lifetime is not allowed in a constant expression"
//@ diag: 61:10 note "in call to 'l.operator()()'"
//@ diag: 66:19 note "in call to 'braced()'"
//@ diag: 67:16 error "constexpr variable 'e' must be initialized by a constant expression"
//@ diag: 67:49 note "non-trivial destruction of lifetime-extended temporary with type 'const Q' used in the result of a constant expression is not yet supported"
//@ diag: 69:18 error "constexpr variable 'l' must be initialized by a constant expression"
//@ diag: 69:18 note "reference to temporary is not a constant expression"
//@ diag: 69:53 note "temporary created here"
struct Q {
  int v;
  constexpr Q(int v) : v(v) {}
  constexpr ~Q() { v = -1; }
};
constexpr int copied() {
  auto h = [] {
    auto l = [&z = static_cast<const Q &>(Q(3))] { return z.v; };
    return l;
  };
  return h()();
}
constexpr int returned() {
  auto h = [] { return [&z = static_cast<const Q &>(Q(3))] { return z.v; }; };
  return h()();
}
constexpr int allocated() {
  auto *l = new auto([&z = static_cast<const Q &>(Q(3))] { return z.v; });
  int r = (*l)();
  delete l;
  return r;
}
constexpr int braced() {
  auto l{[&z = static_cast<const Q &>(Q(3))] { return z.v; }};
  return l();
}
constexpr int a = copied();
constexpr int b = returned();
constexpr int c = allocated();
constexpr int d = braced();
constexpr auto e = [&z = static_cast<const Q &>(Q(3))] { return z.v; };
void f() {
  constexpr auto l = [&z = static_cast<const int &>(3)] { return z; };
}
