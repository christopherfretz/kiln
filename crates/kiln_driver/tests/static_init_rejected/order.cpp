// The order of initialization and destruction beside objects that the second
// fold makes static data: a dynamic initializer that runs first sees their
// value, each destructor runs once, in the reverse order of registration.
extern "C" int printf(const char *, ...);
// Folds, and is not a constant expression: 5000 + k.
#define U(k) (1. / 0. > 0 ? (__builtin_is_constant_evaluated() ? 1000. + k : 5000. + k) : 0.)
const double cd = 5;
struct L { double v; constexpr L(double x) : v(x) {} };
struct D { double v; constexpr D(double x) : v(x) {} ~D() { printf("~D %g\n", v); } };
struct CD {
  double v;
  constexpr CD(double x) : v(x) {}
  constexpr ~CD() { if (!__builtin_is_constant_evaluated()) printf("~CD %g\n", v); }
};
struct Runtime {
  double v;
  Runtime(double x) : v(x) { printf("Runtime %g\n", x); }
  ~Runtime() { printf("~Runtime %g\n", v); }
};

extern L later_object;
extern D later_destroyed;
Runtime first(later_object.v);
Runtime second(later_destroyed.v);
L later_object(U(1));
D later_destroyed(U(2));
CD constexpr_destroyed(U(3));
static D array[2] = {U(4), U(5)};
inline D inline_object(U(6));
CD constexpr_destroyed_list{U(7)};
const D &ref_destroyed = D(U(8));
const L &ref_object = L(U(9));
const double &ref_scalar = U(10);
thread_local D tls(U(11));
thread_local L tls_quiet(cd);
thread_local const D &tls_ref = D(U(12));
template <class T> struct X {
  static D m;
  static inline L n{U(13)};
  static inline D q{cd};
};
template <class T> D X<T>::m(U(14));
template <class T> D vt(U(15));
struct W { L a; D b; constexpr W(double x) : a(x), b(x + 1) {} };
struct Y : W { using W::W; };
W members(U(16));
Y inherited(cd);
Runtime third(ref_object.v + ref_scalar);

void block() {
  static D b(U(18));
  static const D &r = D(U(19));
  static CD c(U(20));
  thread_local D t(U(21));
  printf("block %g %g %g %g\n", b.v, r.v, c.v, t.v);
}

int main() {
  block();
  block();
  printf("%g %g %g %g %g %g\n", X<int>::m.v, X<int>::n.v, X<int>::q.v, vt<int>.v, members.b.v, inherited.b.v);
  printf("%g %g %g %g %g %g\n", tls.v, tls_quiet.v, tls_ref.v, inline_object.v, ref_destroyed.v, array[1].v);
}
