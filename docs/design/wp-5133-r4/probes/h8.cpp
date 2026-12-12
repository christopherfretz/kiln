template<int(*)(int)> struct Y {};
template<int*> struct X {};
template<int N> int ft(int) { return N; }
template<class U> int vt = 0;
struct S {
  template<int N> static int smt(int) { return N; }
  template<class U> static int svt;
  static int sf(int);
  int operator()(int) const;
  constexpr operator int() const { return 2; }
};
template<class U> int S::svt = 0;
S gs;
constexpr S cs{};
template<class T> int t1() { Y<&ft<1>> y; Y<ft<2>> z; return 0; }
int u1 = t1<int>();
template<class T> int t2() { Y<&gs.smt<1>> y; Y<gs.smt<2>> z; return 0; }
int u2 = t2<int>();
template<class T> int t3() { Y<&S::smt<3>> y; Y<S::smt<4>> z; return 0; }
int u3 = t3<int>();
template<class T> int t4() { X<&vt<int>> x; X<&S::svt<int>> y; X<&gs.svt<long>> z; return 0; }
int u4 = t4<int>();
template<class T> int t5() { int a[cs]; int b[cs(1) ? 1 : 2]; return sizeof a + sizeof b; }
template<class T> int t6() { int a[sizeof(Y<&gs.sf>)]; return sizeof a; }
int u6 = t6<int>();
struct D { constexpr D(int) {} constexpr ~D() {} constexpr int v() const { return 1; } };
template<class T> int t7() { int a[D(1).v()]; return sizeof a; }
int u7 = t7<int>();
constexpr int operator""_k(unsigned long long v) { return (int)v; }
struct P { int a; constexpr bool operator==(const P&) const = default; };
template<class T> int t8() { int a[2_k]; int b[P{1} == P{1} ? 1 : 2]; return sizeof a + sizeof b; }
int u8 = t8<int>();
