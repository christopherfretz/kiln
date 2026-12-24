// What a later constant evaluation reads from an object made by a trivial
// default constructor or by `P()`, before and after a definition that comes
// in between.
struct P {
  int a, b;
};
constexpr int late(int);
constexpr int read(const P &p) { return p.b; }
P plain;
P value = P();
const P cvalue = P();
static const P internal = P();
int k1 = __builtin_constant_p(plain.a) ? 1 : 2;
int k2 = __builtin_constant_p(value.a) ? 1 : 2;
int k3 = __builtin_constant_p(cvalue.a) ? 1 : 2;
int k4 = __builtin_constant_p(read(internal)) ? 1 : 2;
int r1 = read(cvalue) + (__builtin_is_constant_evaluated() ? 10 : 20);
int r2 = read(plain) + (__builtin_is_constant_evaluated() ? 10 : 20);
int r3 = late(1) + read(cvalue);
constexpr int late(int i) { return i; }
int k5 = __builtin_constant_p(plain.a) ? 1 : 2;
int k6 = __builtin_constant_p(cvalue.a + late(1)) ? 1 : 2;
int k7 = __builtin_constant_p(read(internal) + late(1)) ? 1 : 2;
int main() {
  return k1 + 2 * k2 + 4 * k3 + 8 * k4 + r1 + r2 + r3 + 3 * k5 + 5 * k6 + k7;
}
