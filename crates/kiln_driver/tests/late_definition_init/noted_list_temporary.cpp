// A noted element of a list says nothing about the array that the constructor
// of a later element initializes: each element is folded on its own, also when
// the list creates temporaries, is written with the class name or is cast. A
// constructor's own array after its own noted member is not constant.
struct Q {
  int q;
};
struct F {
  int f;
  constexpr F() : f(1) {}
};
struct G {
  F f[2];
  constexpr G() {}
};
struct H {
  double d;
  G g;
  int i;
};
struct M {
  double d;
  F f[2];
  constexpr M(double x) : d(x / 0.0) {}
};
H plain = {1.0 / 0.0, G(), 4};
H temporary = {1.0 / 0.0, G(), Q{4}.q};
H named = H{1.0 / 0.0, G(), 4};
H named_temporary = H{1.0 / 0.0, G(), Q{4}.q};
H cast = static_cast<H>(H{1.0 / 0.0, G(), 4});
M ctor(1.0);
int main() {
  return plain.g.f[1].f + temporary.g.f[1].f + named.g.f[1].f + named_temporary.g.f[1].f +
         cast.g.f[1].f + ctor.f[1].f + plain.i + temporary.i + named.i + named_temporary.i;
}
