// [EXT] A class with a member of an opaque enumeration that was laid out
// before the enumeration's definition gave it another alignment keeps that
// layout, in emitted code as for `sizeof` (clang 19 and 22, GCC: 8 7 8).
// kiln's emitted code lays it out anew (8 56 64: docs/status/deviations.md).
//@ std: c++20
//@ xfail(kiln): emitted code lays the class out anew (WP-6246)
//@ expect: run
//@ stdout: 8 7 8
extern "C" int printf(const char *, ...);
extern "C" void *malloc(decltype(sizeof 0));
enum E : char;
struct H { char c; E e; };
static_assert(sizeof(H) == 2);
enum __attribute__((aligned(8))) E : char { X };
int main() {
  int n = 4;
  H *p = (H *)malloc(sizeof(H) * 64);
  printf("%d %d %d\n", (int)(sizeof(H) * n), (int)((char *)&p[n - 1].e - (char *)p),
         (int)((char *)(p + n) - (char *)p));
}
