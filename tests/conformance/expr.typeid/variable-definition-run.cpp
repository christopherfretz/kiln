//@ expect: run
//@ std: c++20
// WP-5656: [expr.typeid]/3, [basic.def.odr]: the operand of `typeid` that is a
// glvalue of polymorphic class type is evaluated, so a templated variable it
// names is odr-used: its definition is instantiated and its initializer runs
// exactly once. kiln instantiated nothing: a reference was null (or undefined
// at link time) and an object silently kept its zeroed storage.
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P() {} int id = 0; }; struct Q : P {}; struct W { P p; Q q; };
struct N { int id = 0; };

int runs[40];
P &mkr(int n) { ++runs[n]; return *new Q; }
P mko(int n) { ++runs[n]; P p; p.id = n; return p; }
W &mkwr(int n) { ++runs[n]; return *new W; }
W mkwo(int n) { ++runs[n]; return W(); }
N &mkn(int n) { ++runs[n]; return *new N; }

template<int I> P &vr = mkr(I);
template<int I> P vo = mko(I);
template<int I> W &wr = mkwr(I);
template<int I> W wo = mkwo(I);
template<int I> N &nr = mkn(I);
template<int I> struct A { static P &r; static P o; static inline P &ir = mkr(I); static inline P io = mko(I); };
template<int I> P &A<I>::r = mkr(I);
template<int I> P A<I>::o = mko(I);
struct M { template<int I> static inline P &r = mkr(I); template<int I> static inline P o = mko(I); };

bool isP(const std::type_info &t) { return &t == &typeid(P); }
bool isQ(const std::type_info &t) { return &t == &typeid(Q); }

const std::type_info &at_namespace_scope = typeid(A<20>::r);
struct Member { const std::type_info &t = typeid(A<21>::r); const std::type_info &u = typeid(vo<22>); };
int count(const std::type_info &) { return 1; }

int main() {
  bool ok = isQ(typeid(vr<1>)) && isP(typeid(vo<2>)) && isQ(typeid(A<3>::r)) && isP(typeid(A<4>::o))
            && isQ(typeid(A<5>::ir)) && isP(typeid(A<6>::io)) && isQ(typeid(M::r<7>)) && isP(typeid(M::o<8>));
  // Through parentheses, an lvalue that is not folded, a member access and a subobject.
  A<11> a; A<12> *pa = nullptr;
  ok = ok && isQ(typeid((vr<9>))) && isP(typeid(*&vo<10>)) && isQ(typeid(a.r)) && isP(typeid(*&pa->o))
       && isP(typeid(wr<13>.p)) && isQ(typeid(*&wo<14>.q));
  // Used twice, and once more by its name.
  ok = ok && isQ(typeid(vr<15>)) && isQ(typeid(vr<15>)) && isP(typeid(vo<16>)) && isP(typeid(vo<16>)) && vo<16>.id == 16;
  // In a lambda, a generic one, a comma and the operand of another `typeid`.
  ok = ok && [] { return isQ(typeid(vr<17>)); }() && [](auto) { return isP(typeid(vo<18>)); }(0)
       && isQ(typeid((count(typeid(A<19>::o)), A<23>::r)));
  ok = ok && isQ(at_namespace_scope) && isQ(Member().t) && isP(Member().u);
  for (int i = 1; i <= 23; ++i) if (runs[i] != 1) return i;
  // The operand is unevaluated: not polymorphic, or the `typeid` is not evaluated.
  ok = ok && &typeid(nr<30>) == &typeid(N) && sizeof(typeid(vr<31>)) && noexcept(typeid(A<32>::r), true);
  using T = decltype(typeid(vo<33>));
  ok = ok && isP(typeid(P(*new P))) && sizeof(typeid(count(typeid(vr<34>)))) != 0;
  for (int i = 30; i <= 34; ++i) if (runs[i] != 0) return 100 + i;
  return ok ? 0 : 200;
}
