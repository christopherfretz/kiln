#pragma once
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual int f() { return 0; } int id = 0; }; struct Q : P {};
inline int runs[10];
inline P &mkr(int n) { ++runs[n]; return *new Q; }
inline P mko(int n) { ++runs[n]; P p; p.id = n; return p; }
template<int I> P &vr = mkr(I);
template<int I> P vo = mko(I);
template<int I> struct A { static P &r; static P o; };
template<int I> P &A<I>::r = mkr(I);
template<int I> P A<I>::o = mko(I);
inline bool same(const std::type_info &a, const std::type_info &b) { return &a == &b; }
inline bool plain() { return same(typeid(vr<1>), typeid(Q)) && same(typeid(*&A<2>::o), typeid(P)); }
inline bool argument(const std::type_info &a = typeid(A<3>::r), const std::type_info &b = typeid(vo<4>)) {
  return same(a, typeid(Q)) && same(b, typeid(P));
}
template<class T> bool shared() { return same(typeid(A<5>::r), typeid(Q)) && same(typeid(*&vo<6>), typeid(P)); }
struct C : P {
  int n = 0;
  bool captures(int k) { return [&] { return same(typeid(*this), typeid(C)) && same(typeid(mkr(k)), typeid(Q)); }(); }
};
inline bool unused(const std::type_info &a = typeid(vo<9>)) { return true; }
