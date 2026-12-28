// Objects initialized with a temporary of a trivial default constructor (`P()`): zero, and not
// evaluated at the declaration either.
struct P {
  int a;
};
struct Mutable {
  mutable int m;
};
struct D {
  int a;
  ~D();
};
P plain = P();
const P cvalue = P();
static P internal = P();
thread_local P tls = P();
inline P inl = P();
constexpr P cexpr = P();
P nested = P(P());
P array[2] = {P(), P()};
const P &ref = P();
Mutable mut = Mutable();
D dtor = D();
template <class T> T var = T();
int local() {
  static P l = P();
  return var<P>.a + l.a + internal.a;
}
int k1 = __builtin_constant_p(cvalue.a) ? 1 : 2;
int k2 = __builtin_constant_p(plain.a) ? 1 : 2;
int k3 = cexpr.a;
D::~D() {}
int main() {
  int sum = plain.a + cvalue.a + tls.a + inl.a + nested.a + array[1].a + ref.a + mut.m + dtor.a;
  return sum + local() + k1 + 10 * k2 + 100 * k3;
}
