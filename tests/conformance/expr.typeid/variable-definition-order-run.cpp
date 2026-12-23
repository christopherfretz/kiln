//@ expect: run
//@ std: c++20
// WP-5656: a variable whose definition an evaluated `typeid` instantiates is
// initialized in the order a plain use gives: a reference where it is named, an
// object with the instantiations at the end of the translation unit, in the
// order named (left to right). The oracle's output is the expected one.
#include <cstdio>
#include <typeinfo>
struct P { virtual ~P() {} int id; P(int i = 0) : id(i) {} };
P &mkr(int i) { std::printf("r%d ", i); return *new P(i); }
P mko(int i) { std::printf("o%d ", i); return P(i); }
int say(const char *s) { std::printf("%s ", s); return 0; }
template<int N> P &vr = mkr(N);
template<int N> P vo = mko(N);
template<int N> struct A { static P &r; static P o; static inline P &ir = mkr(N); static inline P io = mko(N); };
template<int N> P &A<N>::r = mkr(N);
template<int N> P A<N>::o = mko(N);

int before = say("before");
bool t1 = typeid(vr<1>) == typeid(P);
bool t2 = typeid(vo<2>) == typeid(P);
int f() {
  return (typeid(A<3>::r) == typeid(P)) + (typeid(A<4>::o) == typeid(P)) + (typeid(A<5>::ir) == typeid(P)) + (typeid(A<6>::io) == typeid(P));
}
int middle = say("middle");
template<class T> int h() { return (typeid(A<7>::o) == typeid(P)) + (typeid(vr<8>) == typeid(P)) + (typeid(vo<9>) == typeid(P)); }
P &pick(P &a, P &b) { return b; }
int g() { return typeid(pick(vo<10>, A<11>::o)) == typeid(pick(A<12>::o, vo<13>)); }
int after = say("after");
int main() { std::printf("| %d%d%d%d\n", t1, t2, f(), h<int>() + h<char>() + g()); }
