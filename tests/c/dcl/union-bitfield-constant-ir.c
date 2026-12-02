// C23 6.7.3.2 (structure and union specifiers), 6.7.11 (initialization;
// WP-3950): a union constant whose initialized member is a bit-field is
// the bytes the bit-field covers, one `i8` each from the union's start
// (clang `ConstantAggregateBuilder::addBits`; the bits outside the field
// are zero), then the padding to the union's size (`undef` under clang
// 19, zero bytes under clang 20 and later, which zero C's padding). kiln
// emitted the storage unit's type (`{ i32, [4 x i8] }` for `int i : 3`
// in an 8-byte union). Covers an array of unions, a 40-bit field,
// `_Bool`, a one-byte tail, a union in a struct, a static local and a
// local's `__const` copy.
//@ expect: ir
//@ args: -std=c23
union C { int i : 3; long l; };
const union C c[2] = {{.i = 1}, {.l = 2}};
union W { long long x : 40; char ch; };
union W w1 = {.x = 0x123456789a};
union W w2 = {.x = -1};
union B { _Bool b : 1; int x; };
union B b1 = {.b = 1};
union H { short x : 8; char ch; };
union H h1 = {.x = 3};
struct S { int q; union C u; };
struct S s1 = {7, {.i = 2}};
void sink(const void *);
int f(void) {
  union C d = {.i = -2};
  sink(&d);
  static union C s = {.i = 3};
  sink(&s);
  return c[0].i + w1.x + b1.b + h1.x + s1.u.i + s.i;
}
