#include <typeinfo>
#include <cstdio>
struct P { virtual ~P() {} int id; P(int i = 0) : id(i) {} }; struct Q : P { using P::P; };
P &mk(int i) { std::printf("%d ", i); return *new Q(i); } P mo(int i) { std::printf("%d ", i); return P(i); }
template<int N> P &vr = mk(N); template<int N> P vo = mo(N);
template<int N> struct A { static P &r; static P o; static inline P &ir = mk(N + 200); static inline P io = mo(N + 300); };
template<int N> P &A<N>::r = mk(N + 400); template<int N> P A<N>::o = mo(N + 500);
int before = (std::printf("b "), 0);
bool t1 = (&(vr<1>) != nullptr);
bool t2 = (&(vo<2>) != nullptr);
int f() { return ((&(A<3>::r) != nullptr)) + ((&(A<4>::o) != nullptr)) + ((&(A<5>::ir) != nullptr)) + ((&(A<6>::io) != nullptr)); }
template<class T> int h() { return ((&(A<7>::o) != nullptr)) + ((&(vr<8>) != nullptr)) + ((&(vo<9>) != nullptr)) + (typeid(A<sizeof(T)>::r) == typeid(Q)); }
P &pick(P &a, P &b) { return b; }
int after = (std::printf("a "), 0);
int main() { int s = f() + h<int>() + h<char>() + ((&(pick(vo<10>, A<11>::o)) != nullptr)); std::printf("| %d%d%d ids %d %d\n", t1, t2, s, vo<2>.id, A<4>::o.id); }
