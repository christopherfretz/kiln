// [class.union]/2, [class.bit]/1 (WP-3950): a union constant whose active
// member is a bit-field is the bytes the bit-field covers, one `i8` each
// from the union's start (clang `ConstStructBuilder::AppendBitField`
// through `ConstantAggregateBuilder::addBits`; the bits outside the field
// are zero), then `undef` padding to the union's size (`i8` for one
// byte, also after a member that is no bit-field). kiln emitted the
// storage unit's type (`{ i32, [4 x i8] }` for `int i : 3` in an 8-byte
// union). Covers arrays of unions, a field wider than four bytes, an
// over-aligned union, a zero-width bit-field before the active member,
// `bool`, a field that fills the union, a union in a struct, a constexpr
// local's `__const` copy, a non-constant local's `__const` copy and
// template parameter objects.
union C { int i : 3; long l; };
constexpr C c[2] = {{.i = 1}, {.l = 2}};
const C *pc = c;
C cm[3] = {{.i = -1}, {.i = 2}, {.l = 7}};
union W { long long x : 40; char ch; };
W w1 = {.x = 0x123456789a};
W w2 = {.x = -1};
union alignas(16) A { int i : 5; char ch; };
A a1 = {.i = -3};
union Z { unsigned : 0; int k : 4; double d; };
Z z1 = {.k = 5};
union B { bool b : 1; int x; };
B b1 = {.b = true};
union O { unsigned v : 12; short s; };
O o1 = {.v = 0xabc};
union H { short x : 8; char ch; };
H h1 = {.x = 3};
union T { char c[3]; short s; };
T t1 = {.c = {1, 2, 3}};
union K { int i : 32; };
K k1 = {.i = 0x01020304};
union M { unsigned long long x : 64; };
M m1 = {.x = 1};
struct S { int q; C u; };
S s1 = {7, {.i = 2}};
C e0 = {.i = 0};
void sink(const void *);
void locals() {
  constexpr C lc = {.i = 1};
  sink(&lc);
  C ld = {.i = -2};
  sink(&ld);
  const C le[2] = {{.i = 3}, {.l = 9}};
  sink(le);
}
struct P { C u; int k; };
template <P p> const P *tpo() { return &p; }
template <C p> const C *tpo_union() { return &p; }
const P *use_tpo() { return tpo<P{{.i = 2}, 4}>(); }
const C *use_tpo_union() { return tpo_union<C{.i = 3}>(); }
int read() { return pc[0].i + cm[1].i + w1.x + a1.i + z1.k + b1.b + o1.v; }
