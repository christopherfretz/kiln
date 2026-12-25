// [class.temporary]/6, [expr.const]: the temporary of a default member
// initializer that a parenthesized aggregate initialization uses is
// extended by the variable, so it has static storage duration with it and
// a constexpr variable can refer to it, as in the braced form. (clang
// marks it as extended by the member and rejects the constexpr variable,
// though it extends the temporary at run time.)
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 and 22 reject the variables, "reference to temporary is not a constant expression"
//@ xfail(gcc): GCC 14 and 16.1 do not extend the temporary in a parenthesized initialization
struct I { int k; const int &r = 7; };
struct OI { I i; int k; };
constexpr I a(1);
static_assert(a.r == 7);
constexpr I b = I(1);
static_assert(b.r == 7);
constexpr OI c(I(1), 2);
static_assert(c.i.r == 7);
int f() {
  static constexpr I l(1);
  static_assert(l.r == 7);
  return l.r;
}
