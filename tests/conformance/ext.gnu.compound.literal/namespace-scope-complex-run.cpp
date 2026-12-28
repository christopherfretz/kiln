// Namespace-scope compound literals of complex type ([GNU]; C99 6.5.2.5p3)
// with one clause: the clause is converted to the complex type and gives the
// whole value (a real operand the real part, the imaginary part zero), as
// clang's CheckComplexType does for a list of fewer than two clauses. Each is
// a constant initializer: of a variable, a constexpr variable, a static
// local, a static data member and a variable template.
//@ expect: run
//@ exit: 0
using CI = _Complex int;
using CF = _Complex float;
using CD = _Complex double;
_Complex int ci = (_Complex int){5};
_Complex double cd = (_Complex double){5};
_Complex double cd2 = (_Complex double){2.5};
_Complex float cf = (_Complex float){5};
_Complex float cf2 = (_Complex float){2.5f};
_Complex int none = (_Complex int){};
_Complex int paren = (_Complex int){(5)};
CD widened = (CD){(CF){1, 2}};
CD from_int = (CD){(CI){3, 4}};
CI truncated = (CI){(CD){5.5, 6.5}};
CI same = (CI){(CI){7, 8}};
CD imaginary = (CD){2.0i};
constexpr CI kci = (CI){5};
constexpr CD kcd = (CD){(CF){1, 2}};
static_assert(__real__ kci == 5 && __imag__ kci == 0);
static_assert(__real__ kcd == 1 && __imag__ kcd == 2);
struct S {
  static inline CI m = (CI){5};
  static constexpr CD k = (CD){2.5};
  static CI out;
};
CI S::out = (CI){6};
static_assert(__real__ S::k == 2.5 && __imag__ S::k == 0);
template<class T> _Complex int vt = (_Complex int){T(9)};
struct A { _Complex int c; int z; };
A agg = (A){5};
A agg2 = (A){5, 6};
const _Complex int *arr = (_Complex int[3]){5, {6, 7}};
template<class T> bool is(T c, double re, double im) { return __real__ c == re && __imag__ c == im; }
bool locals() {
  static CI s = (CI){5};
  static constexpr CD k = (CD){(CI){3, 4}};
  return is(s, 5, 0) && is(k, 3, 4);
}
int main() {
  if (!is(ci, 5, 0) || !is(cd, 5, 0) || !is(cd2, 2.5, 0)) return 1;
  if (!is(cf, 5, 0) || !is(cf2, 2.5, 0) || !is(none, 0, 0) || !is(paren, 5, 0)) return 2;
  if (!is(widened, 1, 2) || !is(from_int, 3, 4) || !is(truncated, 5, 6)) return 3;
  if (!is(same, 7, 8) || !is(imaginary, 0, 2)) return 4;
  if (!is(S::m, 5, 0) || !is(S::out, 6, 0) || !is(vt<int>, 9, 0) || !locals()) return 5;
  if (!is(agg.c, 5, 0) || agg.z != 0 || !is(agg2.c, 5, 0) || agg2.z != 6) return 6;
  return is(arr[0], 5, 0) && is(arr[1], 6, 7) && is(arr[2], 0, 0) ? 0 : 7;
}
