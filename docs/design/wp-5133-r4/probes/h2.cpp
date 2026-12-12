template<int*> struct X {};
template<const int&> struct XR {};
template<int> struct XI {};
template<class T> int c1() { static int s; return [&] { X<&s> x; return 0; }(); }
int uc1 = c1<int>();
template<class T> int c2() { const int n = 2; return [=] { XI<n> x; int a[n]; return (int)sizeof a; }(); }
int uc2 = c2<int>();
template<class T> int c3() { static const int k = 2; return [] { XR<k> x; return 0; }(); }
int uc3 = c3<int>();
template<class T> int c4() { return [p = 0](auto) mutable { static int s; X<&s> x; return p; }(1); }
int uc4 = c4<int>();
template<class T> struct N1 { template<class U> int m() { static int s; return [](auto) { X<&s> x; struct L { int q() { static int t; X<&t> y; X<&s> z; return 0; } }; return L().q(); }(1); } };
int un1 = N1<int>().m<long>();
int nt1() { static int s; return [] { return [](auto) { X<&s> x; return 0; }(1); }(); }
int nt2() { return [](auto) { extern int he; X<&he> x; return 0; }(1); }
int he;
int nt3() { extern int hf2; return [](auto) { X<&hf2> x; return 0; }(1); }
int hf2;
template<class T> int two() { extern int hk; X<&hk> x; return 0; }
int utwo = two<int>() + two<long>();
int hk;
template<class T> int two_a() { extern int hm; X<&hm> x; return 0; }
template<class T> int two_b() { extern int hm; return 0; }
int utwo2 = two_b<int>() + two_a<int>();
int hm;
template<class T> int lb() { static int s; struct L : X<&s> {}; L l; (void)l; return 0; }
int ulb = lb<int>();
template<class T> int ne() { static int s; auto l = []() noexcept(&s != nullptr) { return 0; }; return l(); }
int une = ne<int>();
template<class T> int dt() { static int s; decltype(X<&s>{}) x; (void)x; return 0; }
int udt = dt<int>();
template<class... Ts> int pk() { return (0 + ... + [] { static int s; X<&s> x; return (int)sizeof(Ts); }()); }
int upk = pk<int, long>();
struct P { int* p; };
template<P> struct ZP {};
template<class T> int cp() { static int s; ZP<P{&s}> z; (void)z; return 0; }
int ucp = cp<int>();
template<class T> int tr() { static int s; auto l = []() -> X<&s>* { return nullptr; }; return l() == nullptr; }
int utr = tr<int>();
template<class T> constexpr int cx() { static constexpr int s = 2; XI<s> x; XR<s> y; return 0; }
int ucx = cx<int>();
template<class T> int ex1() { extern int hn; return [] { X<&hn> x; return 0; }(); }
int uex1 = ex1<int>();
int hn;
template<class T> int ex2() { struct L { int m() { extern int ho; X<&ho> x; return 0; } }; return L().m(); }
int uex2 = ex2<int>();
int ho;
template<class T> int ex3() { extern int hp[2]; X<&hp[1]> x; X<hp> y; return 0; }
int uex3 = ex3<int>();
int hp[2];
template<class T> int ex4() { extern const int hq; XR<hq> x; return 0; }
int uex4 = ex4<int>();
extern const int hq = 3;
namespace M { template<class T> int ex5() { extern int hr; X<&hr> x; return 0; } }
int uex5 = M::ex5<int>();
namespace M { int hr; }
int hr;
