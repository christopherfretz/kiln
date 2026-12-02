// C23 6.7.3.2, 6.7.11 (WP-3950): a union constant whose initialized
// member is a bit-field reads back its value, sign-extended for a signed
// field, from an array element, a global, a union in a struct, a static
// local and a local initialized from a `__const` copy. kiln emitted the
// constant as the storage unit's type; the bytes are now clang's
// (`addBits`), and the values must survive the change.
//@ expect: run
//@ args: -std=c23
//@ stdout: c 1 2 -1
//@ stdout: w 123456789a -1
//@ stdout: b 1 h 3 s 7 2
//@ stdout: local -2 3
int printf(const char *, ...);
union C { int i : 3; long l; };
const union C c[3] = {{.i = 1}, {.l = 2}, {.i = -1}};
union W { long long x : 40; char ch; };
union W w1 = {.x = 0x123456789a};
union W w2 = {.x = -1};
union B { _Bool b : 1; int x; };
union B b1 = {.b = 1};
union H { short x : 8; char ch; };
union H h1 = {.x = 3};
struct S { int q; union C u; };
struct S s1 = {7, {.i = 2}};
int main(void) {
  printf("c %d %ld %d\n", (int)c[0].i, c[1].l, (int)c[2].i);
  printf("w %llx %lld\n", (long long)w1.x, (long long)w2.x);
  printf("b %d h %d s %d %d\n", (int)b1.b, (int)h1.x, s1.q, (int)s1.u.i);
  union C d = {.i = -2};
  static union C s = {.i = 3};
  printf("local %d %d\n", (int)d.i, (int)s.i);
}
