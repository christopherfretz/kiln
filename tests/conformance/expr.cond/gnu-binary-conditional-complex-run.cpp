// GNU `x ?: y` ([expr.cond]; the middle operand omitted) with operands of
// complex type: `x` is evaluated once, is true when either part is not zero,
// and is the result, both parts of it, when it is true.
//@ expect: run
//@ exit: 0
using CI = _Complex int;
using CD = _Complex double;
template<class T> constexpr bool is(T c, double re, double im) { return __real__ c == re && __imag__ c == im; }
static_assert(is((CI){5, 1} ?: (CI){6}, 5, 1));
static_assert(is((CI){0} ?: (CI){6, 1}, 6, 1));
static_assert(is((CI){0, 1} ?: (CI){6}, 0, 1));
static_assert(is((CI)5 ?: 6, 5, 0));
static_assert(is((CD)(CI){0, 2} ?: (CD){3, 4}, 0, 2));
static_assert(is(((CI){0} ?: (CI){0}) ?: ((CI){0} ?: (CI){5, 4}), 5, 4));
constexpr CI step(int &n) { return CI{++n, 2}; }
constexpr bool once() {
  int n = 0;
  CI c = step(n) ?: (CI){9};
  return n == 1 && is(c, 1, 2);
}
static_assert(once());
constexpr bool glvalue() {
  CI a{0}, b{7, 8};
  CI c = a ?: b;
  return is(c, 7, 8) && is(b ?: a, 7, 8);
}
static_assert(glvalue());
constexpr bool discarded() {
  (void)((CI){5} ?: (CI){6});
  return ((CI){5} ?: (CI){0}) ? true : false;
}
static_assert(discarded());
CI global = (CI){0} ?: (CI){6, 1};
int main() { return is(global, 6, 1) && once() && glvalue() && discarded() ? 0 : 1; }
