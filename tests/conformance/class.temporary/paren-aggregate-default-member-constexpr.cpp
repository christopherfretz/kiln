// [class.temporary]/6, [expr.const]: the temporary of a default member
// initializer that a parenthesized aggregate initialization uses lives as
// long as the variable during constant evaluation too, also in a nested
// aggregate.
//@ expect: compile-ok
//@ std: c++20
//@ xfail(gcc): GCC 14 and 16.1 do not extend the temporary in a parenthesized initialization
struct Q {
  int v;
  int *p;
  constexpr Q(int v, int *p = nullptr) : v(v), p(p) {}
  constexpr ~Q() {
    if (p) *p = *p * 10 + v;
    v = -1;
  }
};
struct D { int *p; const Q &r = Q(3, p); };
struct Outer { D d; int k; };
constexpr int paren() {
  int o = 1;
  {
    D x(&o);
    Q b(4, &o);
    o = o * 10 + x.r.v;
  }
  return o;
}
static_assert(paren() == 1343);
constexpr int nested() {
  int o = 1;
  {
    Outer x(D(&o), 2);
    Q b(4, &o);
    o = o * 10 + x.d.r.v;
  }
  return o;
}
static_assert(nested() == 1343);
constexpr int braced() {
  int o = 1;
  {
    D x{&o};
    Q b(4, &o);
    o = o * 10 + x.r.v;
  }
  return o;
}
static_assert(braced() == 1343);
