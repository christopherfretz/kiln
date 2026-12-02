// [class.union]/2, [class.bit]/1, [dcl.init.aggr]/5 (WP-3950): a union
// constant whose active member is a bit-field (an initializer list's
// designator, or a constexpr function's assignment) reads back its value,
// sign-extended for a signed field, from an array element, a global, a
// union in a struct, a constexpr local, a non-constant local and a
// template parameter object. kiln emitted the constant as the storage
// unit's type; the bytes are now clang's (`addBits`), and the values
// must survive the change.
//@ expect: run
//@ stdout: c 1 2
//@ stdout: cm -1 2 7
//@ stdout: w 123456789a -1
//@ stdout: a -3 b 1 o abc k 5
//@ stdout: s 7 2 mk -4
//@ stdout: local 1 -2 3 9
//@ stdout: tpo 2 4 3
extern "C" int printf(const char *, ...);
union C { int i : 3; long l; };
constexpr C c[2] = {{.i = 1}, {.l = 2}};
C cm[3] = {{.i = -1}, {.i = 2}, {.l = 7}};
union W { long long x : 40; char ch; };
W w1 = {.x = 0x123456789a};
W w2 = {.x = -1};
union alignas(16) A { int i : 5; char ch; };
A a1 = {.i = -3};
union B { bool b : 1; int x; };
B b1 = {.b = true};
union O { unsigned v : 12; short s; };
O o1 = {.v = 0xabc};
union Z { unsigned : 0; int k : 4; double d; };
Z z1 = {.k = 5};
struct S { int q; C u; };
S s1 = {7, {.i = 2}};
constexpr C mk() {
  C x{.l = 0};
  x.i = -4;
  return x;
}
C m = mk();
struct P { C u; int k; };
template <P p> const P *tpo() { return &p; }
template <C p> const C *tpo_union() { return &p; }
void locals(const C *&pc, const C *&pd, const C *&pe) {
  static constexpr C lc = {.i = 1};
  pc = &lc;
  static C ld;
  C t = {.i = -2};
  ld = t;
  pd = &ld;
  static C le[2];
  const C lt[2] = {{.i = 3}, {.l = 9}};
  le[0] = lt[0];
  le[1] = lt[1];
  pe = le;
}
int main() {
  const C *volatile pc = c;
  printf("c %d %ld\n", (int)pc[0].i, pc[1].l);
  printf("cm %d %d %ld\n", (int)cm[0].i, (int)cm[1].i, cm[2].l);
  printf("w %llx %lld\n", (long long)w1.x, (long long)w2.x);
  printf("a %d b %d o %x k %d\n", (int)a1.i, (int)b1.b, (unsigned)o1.v, (int)z1.k);
  printf("s %d %d mk %d\n", s1.q, (int)s1.u.i, (int)m.i);
  const C *lc;
  const C *ld;
  const C *le;
  locals(lc, ld, le);
  printf("local %d %d %d %ld\n", (int)lc->i, (int)ld->i, (int)le[0].i, le[1].l);
  const P *p = tpo<P{{.i = 2}, 4}>();
  const C *u = tpo_union<C{.i = 3}>();
  printf("tpo %d %d %d\n", (int)p->u.i, p->k, (int)u->i);
}
