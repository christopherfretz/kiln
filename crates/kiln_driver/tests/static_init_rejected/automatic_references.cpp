// The binding of an automatic reference: folded outside a constant context when
// it is not constant (clang 19 and 22 print the same).
extern "C" int printf(const char *, ...);
#define C __builtin_is_constant_evaluated()
int a = 1, b = 2; const double d = 1;
int arr[3] = {10, 11, 12};
struct B { int x; }; struct D : B { int y; } obj{{3}, 4};
constexpr int &pick() { return C ? a : b; }
int main() {
  int &r1 = C ? a : b; const int &r2 = C ? a : b; int &r3 = pick(); int &r4 = 1. / 0. > 0 ? (C ? a : b) : arr[0];
  int &r5 = arr[(int)d]; int &r6 = arr[(int)d + (C ? 0 : 1)]; const int &r7 = C ? 5 : 6; const int &r8 = 1. / 0. > 0 ? (C ? 5 : 6) : 0;
  B &r9 = obj; auto &&r10 = C ? a : b; const double &r11 = 1. / 0. > 0 ? (C ? 5. : 6.) : 0; int &r12 = arr[d > 0 ? 2 : 0];
  static int c = 3, e = 4;
  int l = 5, m = 6;
  int &s1 = 1. / 0. > 0 ? (C ? c : e) : c; int &s2 = C ? c : e; int &s3 = 1. / 0. > 0 ? (C ? l : m) : l;
  printf("%d %d %d %d %d %d %d %d %d %d %g %d, %d %d %d\n", r1, r2, r3, r4, r5, r6, r7, r8, r9.x, r10, r11, r12, s1, s2, s3);
}
