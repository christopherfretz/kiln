//@ expect: run
//@ std: c++20
// WP-5656: a variable named by an evaluated `typeid` in a default argument is
// odr-used by the calls that use the argument ([dcl.fct.default]/5): its
// definition is instantiated once, and not for an argument no call uses unless
// the variable may be usable in constant expressions (a reference).
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P() {} int id = 0; }; struct Q : P {};
int runs[40];
P &mkr(int n) { ++runs[n]; return *new Q; }
P mko(int n) { ++runs[n]; P p; p.id = n; return p; }
template<int I> P &vr = mkr(I);
template<int I> P vo = mko(I);
template<int I> struct A { static P &r; static P o; };
template<int I> P &A<I>::r = mkr(I);
template<int I> P A<I>::o = mko(I);

bool same(const std::type_info &a, const std::type_info &b) { return &a == &b; }
bool used(const std::type_info &a = typeid(vr<1>), const std::type_info &b = typeid(vo<2>),
          const std::type_info &c = typeid(A<3>::r), const std::type_info &d = typeid(*&A<4>::o)) {
  return same(a, typeid(Q)) && same(b, typeid(P)) && same(c, typeid(Q)) && same(d, typeid(P));
}
struct S { bool f(const std::type_info &a = typeid(*&A<5>::o)) { return same(a, typeid(P)); } };
template<class T> struct D { bool f(const std::type_info &a = typeid(*&A<6>::o)) { return same(a, typeid(P)); } };
template<class T> bool g(T, const std::type_info &a = typeid(*&A<7>::o)) { return same(a, typeid(P)); }

bool unused(const std::type_info &a = typeid(vo<20>), const std::type_info &b = typeid(A<21>::o),
            const std::type_info &c = typeid(vr<8>)) { return true; }

int main() {
  bool ok = used() && used() && S().f() && D<int>().f() && D<long>().f() && g(0) && g(0L);
  for (int i = 1; i <= 8; ++i) if (runs[i] != 1) return i;
  for (int i = 20; i <= 21; ++i) if (runs[i] != 0) return i;
  return ok ? 0 : 100;
}
