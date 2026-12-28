// A `_Complex` object's list of one element ([GNU]; clang
// `ComplexExprEvaluator::VisitInitListExpr`): the element is the whole
// value, so a real one gives a zero imaginary part and a complex one keeps
// both parts; a list of two holds the parts, an empty list is zero. Of
// static storage, in every place an initializer is evaluated (WP-5584).
//@ expect: run
extern "C" int printf(const char *, ...);
#define CK(c, r, i)                                                           \
  do {                                                                        \
    if (__real__(c) != (r) || __imag__(c) != (i)) {                           \
      printf("line %d: %g %g\n", __LINE__, (double)__real__(c),               \
             (double)__imag__(c));                                            \
      bad = 1;                                                                \
    }                                                                         \
  } while (0)

_Complex int lit = (_Complex int){1};
_Complex double dbl = (_Complex double){2.5};
_Complex double conv = (_Complex double){3};
_Complex float flt = {1.5f};
_Complex int plain = {2};
_Complex int brace{3};
_Complex int imag = {4i};
_Complex int two = (_Complex int){1, 2};
_Complex int empty = (_Complex int){};
_Complex int nested = {{5}};
constexpr _Complex int z = {6, 7};
_Complex int whole = {z};
_Complex int whole2 = (_Complex int){z};
_Complex double whole3 = {(_Complex double)z};
_Complex int whole4 = (_Complex int){(_Complex int){8, 9}};
const _Complex int cst = (_Complex int){10};
constexpr _Complex int cexpr = (_Complex int){11};
static_assert(__real__ cexpr == 11 && __imag__ cexpr == 0, "");
struct S {
  int k;
  _Complex int c;
};
S mem = {9, {12}};
S mem2 = {9, (_Complex int){13}};
struct D {
  _Complex int c = {14};
};
D dflt;
union U {
  char k;
  _Complex int c;
};
U un = {.c = {15}};
_Complex int arr[3] = {{16}, (_Complex int){17}, {z}};
thread_local _Complex int tls = (_Complex int){18};
typedef _Complex int CI;
const CI &ref = CI{19};
int discarded = ((void)(_Complex int){1}, 20);
constexpr int in_call() {
  _Complex int a = (_Complex int){3}, b = {z};
  (void)(_Complex int){1};
  return __real__ a + __imag__ a + __real__ b + __imag__ b;
}
static_assert(in_call() == 16, "");

int main() {
  int bad = 0;
  static _Complex int loc = (_Complex int){21};
  static _Complex int loc2 = {22};
  CK(lit, 1, 0);
  CK(dbl, 2.5, 0);
  CK(conv, 3, 0);
  CK(flt, 1.5f, 0);
  CK(plain, 2, 0);
  CK(brace, 3, 0);
  CK(imag, 0, 4);
  CK(two, 1, 2);
  CK(empty, 0, 0);
  CK(nested, 5, 0);
  CK(whole, 6, 7);
  CK(whole2, 6, 7);
  CK(whole3, 6, 7);
  CK(whole4, 8, 9);
  CK(cst, 10, 0);
  CK(cexpr, 11, 0);
  CK(mem.c, 12, 0);
  CK(mem2.c, 13, 0);
  CK(dflt.c, 14, 0);
  CK(un.c, 15, 0);
  CK(arr[0], 16, 0);
  CK(arr[1], 17, 0);
  CK(arr[2], 6, 7);
  CK(tls, 18, 0);
  CK(ref, 19, 0);
  CK(loc, 21, 0);
  CK(loc2, 22, 0);
  return bad || discarded != 20;
}
