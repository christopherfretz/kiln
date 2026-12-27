// [dcl.enum]/5, [expr.add]: a pointer to an enumeration, or to an array of
// it, named in the enumeration's own enumerator list steps by the size the
// `}` settles, in a constant initializer and at run time.
//@ std: c++20
//@ expect: run
//@ stdout: 16 24 48 24 | 16 24 48
extern "C" int printf(const char *, ...);
extern char raw[128];
enum P { PA, PB = ((P *)0 == nullptr), PC = 1LL << 40 };
P *p = (P *)raw + 2;
enum A { AA, AB = ((A(*)[3])0 == nullptr), AC = 1LL << 40 };
A (*a)[3] = (A(*)[3])raw + 1;
enum M { MA, MB = ((M(*)[2][3])0 == nullptr), MC = 1LL << 40 };
M (*m)[2][3] = (M(*)[2][3])raw + 1;
enum R { RA, RB = ((R(*)[3])0 == nullptr), RC = 1LL << 40 };
R (*r)[3] = &((R(*)[3])raw)[1];
alignas(16) char raw[128];
int main() {
  printf("%d %d %d %d | ", int((char *)p - raw), int((char *)a - raw), int((char *)m - raw),
         int((char *)r - raw));
  p += 0, ++a, ++m;
  printf("%d %d %d\n", int((char *)p - raw), int((char *)a - raw) - 24, int((char *)m - raw) - 48);
}
