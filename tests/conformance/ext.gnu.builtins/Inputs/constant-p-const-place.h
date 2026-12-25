// A declaration that is `const` only where it stands in the text after the
// preprocessor says so: for each row whether a plain call and one in a
// statement expression are constant, and whether they are run. The number of
// runs is not printed: at -O0 it depends on the target, because code
// generation for ARM keeps a call of a `const` function without a use.
extern "C" int printf(const char *, ...);
#define F static inline __attribute__((always_inline)) int
#define CONST __attribute__((const))
#define DECL CONST int h(int);
#define ID(...) __VA_ARGS__
#define NEST ID(DECL)
#define BLOCK { DECL }
#define BLOCK_AND_PLAIN { DECL } int h(int);
#define WRAP(...) { __VA_ARGS__ }
#define OPEN {
#define CLOSE }
#define BOTH (__builtin_constant_p(h(a)) * 10 + __builtin_constant_p(({ h(a); })))
#define ASK int r = BOTH;
int calls;
int h(int);

// The block has ended: it does not count.
F ended1(int a) { { DECL } int h(int); return BOTH; }
F ended2(int a) { BLOCK int h(int); return BOTH; }
F ended3(int a) { BLOCK_AND_PLAIN return BOTH; }
F ended4(int a) { { NEST } int h(int); ASK return r; }
F ended5(int a) { WRAP(CONST int h(int);) int h(int); return BOTH; }
F ended6(int a) { ID({ CONST int h(int); } int h(int);) return BOTH; }
F ended7(int a) { OPEN CONST int h(int); CLOSE int h(int); return BOTH; }
F ended8(int a) { { CONST int h(int); } ID(int h(int);) ASK return r; }
F ended9(int a) {
  {
#include "constant-p-const-place-decl.h"
  }
  int h(int);
  return BOTH;
}

// The block has not: it does.
F open1(int a) { DECL int h(int); return BOTH; }
F open2(int a) { ID(CONST int h(int); int h(int);) return BOTH; }
F open3(int a) { NEST OPEN int h(int); return BOTH; CLOSE }
F open4(int a) { CONST int h(int); ID(int h(int);) ASK return r; }
F open5(int a) {
#include "constant-p-const-place-decl.h"
  int h(int);
  return BOTH;
}

// After the call in the same generic lambda: it does not.
F after1(int a) { return [](auto a) { int h(int); ASK { CONST int h(int); } return r; }(a); }
F after2(int a) { return [](auto a) { int h(int); ASK CONST int h(int); return r; }(a); }
F after3(int a) { return [](auto a) { int h(int); ASK BLOCK return r; }(a); }
template <class T> F in_template(T a) {
  return [](auto a) { int h(int); ASK { CONST int h(int); } return r; }(a);
}
F after4(int a) { return in_template(a); }
F after5(int a) {
  auto l = [](auto a) { int h(int); ASK return r; };
  CONST int h(int);
  return l(a);
}
// Before it, it does.
F before1(int a) { return [](auto a) { CONST int h(int); int h(int); ASK return r; }(a); }
F before2(int a) { return [](auto a) { DECL int h(int); ASK { int h(int); } return r; }(a); }
F before3(int a) {
  CONST int h(int);
  auto l = [](auto a) { int h(int); ASK return r; };
  int h(int);
  return l(a);
}

inline int h(int i) { ++calls; return i + 1; }

#define ROW(f) { int r = f(3); printf("%02d/%d ", r, !!calls); calls = 0; }
int main() {
  ROW(ended1) ROW(ended2) ROW(ended3) ROW(ended4) ROW(ended5) ROW(ended6) ROW(ended7) ROW(ended8)
  ROW(ended9)
  printf("| ");
  ROW(open1) ROW(open2) ROW(open3) ROW(open4) ROW(open5)
  printf("| ");
  ROW(after1) ROW(after2) ROW(after3) ROW(after4) ROW(after5)
  printf("| ");
  ROW(before1) ROW(before2) ROW(before3)
  printf("end\n");
}
