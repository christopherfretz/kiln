//@ expect: run
//@ std: c++20
// WP-5656: a non-dependent operand of an evaluated `typeid` is shared by the
// template's instantiations. The variable it names is odr-used by each of them
// and instantiated once; when the template is never instantiated only a
// variable that may be usable in constant expressions (a reference) is
// instantiated, with its definition. A dependent operand names its own variable.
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
int count(const std::type_info &) { return 1; }

template<class T> bool twice() {
  return &typeid(vr<1>) == &typeid(Q) && &typeid(vo<2>) == &typeid(P) && &typeid(A<3>::r) == &typeid(Q)
         && &typeid(*&A<4>::o) == &typeid(P) && &typeid((count(typeid(*&A<5>::o)), vo<6>)) == &typeid(P);
}
template<class T> struct C {
  const std::type_info &m = typeid(*&A<7>::o);
  bool f() { return [](auto) { return &typeid(*&A<8>::o) == &typeid(P); }(0); }
  bool never() { return &typeid(vo<20>) == &typeid(P); }
};
template<int I> bool dependent() { return &typeid(A<I>::r) == &typeid(Q) && &typeid(*&vo<I + 1>) == &typeid(P); }
template<class T> bool never() { return &typeid(vo<21>) == &typeid(P) && &typeid(A<22>::o) == &typeid(P); }
template<class T> bool never_reference() { return &typeid(vr<9>) == &typeid(P); }

int main() {
  bool ok = twice<int>() && twice<long>() && &C<int>().m == &typeid(P) && C<int>().f() && C<long>().f()
            && dependent<10>() && dependent<12>();
  for (int i = 1; i <= 13; ++i) if (runs[i] != 1) return i;
  for (int i = 20; i <= 22; ++i) if (runs[i] != 0) return i;
  return ok ? 0 : 100;
}
