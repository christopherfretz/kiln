// A braced list of one clause initializing an object of GNU complex type in
// constant evaluation ([dcl.init.list]/3.9 for a scalar; clang's
// ComplexExprEvaluator::VisitInitListExpr): the clause, converted to the
// complex type, is the whole value; it is not the real part of a list of two.
//@ expect: compile-ok
using CI = _Complex int;
using CF = _Complex float;
using CD = _Complex double;
template<class T> constexpr bool is(T c, double re, double im) { return __real__ c == re && __imag__ c == im; }
// One case for each conversion to a complex type.
constexpr CI int_real{5};
constexpr CD int_to_double = {5};
constexpr CD float_real{2.5};
constexpr CI int_complex{(_Complex short){3, 4}};
constexpr CD float_complex{(CF){1, 2}};
constexpr CD int_complex_to_float{(CI){3, 4}};
constexpr CI float_complex_to_int = {(CD){5.5, 6.5}};
static_assert(is(int_real, 5, 0) && is(int_to_double, 5, 0) && is(float_real, 2.5, 0));
static_assert(is(int_complex, 3, 4) && is(float_complex, 1, 2));
static_assert(is(int_complex_to_float, 3, 4) && is(float_complex_to_int, 5, 6));
static_assert(is(CI{}, 0, 0) && is(CI{5}, 5, 0) && is((CI){(CI){5, 6}}, 5, 6));
// Where a complex object is initialized.
constexpr int arg(CI c, CI d = {7}) { return __real__ c * 10 + __real__ d + __imag__ c + __imag__ d; }
static_assert(arg({5}) == 57 && arg(5, {6}) == 56);
constexpr CI ret(int i) { return {i}; }
static_assert(is(ret(5), 5, 0));
struct M {
  CI a{5};
  CD b = {6};
  CI c;
  constexpr M(int i) : c{i} {}
};
static_assert(is(M(7).a, 5, 0) && is(M(7).b, 6, 0) && is(M(7).c, 7, 0));
union U { CI c; char d; };
constexpr bool objects() {
  CI a[4] = {5, {6}, {7, 8}};
  if (!is(a[0], 5, 0) || !is(a[1], 6, 0) || !is(a[2], 7, 8) || !is(a[3], 0, 0)) return false;
  U u{{9}};
  if (!is(u.c, 9, 0)) return false;
  auto *p = new CI{5};
  bool ok = is(*p, 5, 0);
  delete p;
  const CI &r{6};
  CI v;
  v = {8};
  return ok && is(r, 6, 0) && is(v, 8, 0) && [c = CI{5}] { return is(c, 5, 0); }();
}
static_assert(objects());
// The list as an operand.
static_assert(__real__ (CI){5} == 5 && __imag__ (CI){5} == 0 && (CI){5} == 5);
static_assert((bool)(CI){5} && !(bool)(CI){0} && is(-(CI){5}, -5, 0));
constexpr bool discarded() {
  (void)(CI){5};
  return true;
}
static_assert(discarded());
