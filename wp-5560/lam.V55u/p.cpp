constexpr auto lam = [](int v) { return v + 1; };
namespace N { const int m = lam(1); int f(long); int f2(decltype(lam(1), 1L)); template<class T> const int vt = lam(1); template<class T> int ft(decltype(lam(1), 1L)); template<class T> concept K = lam(1) == 2; enum { en = lam(1) }; template<class T> struct CT { int a = lam(1); }; }
struct S { static const int m; static int f(long); };
const int S::m = lam(1);
int S::f(decltype(lam(1), 1L)) { return 0; }
template <unsigned long R> struct P {};
template <class T> using A1 = P<sizeof(^^N::m)>;
template <class T> using A2 = P<sizeof(^^N::f2)>;
template <class T> using A3 = P<sizeof(^^N::vt)>;
template <class T> using A4 = P<sizeof(^^N::vt<int>)>;
template <class T> using A5 = P<sizeof(^^N::ft)>;
template <class T> using A6 = P<sizeof(^^N::ft<int>)>;
template <class T> using A7 = P<sizeof(^^N::K)>;
template <class T> using A8 = P<sizeof(^^N::en)>;
template <class T> using A9 = P<sizeof(^^N::CT)>;
template <class T> using B1 = P<sizeof(^^S::m)>;
template <class T> using B2 = P<sizeof(^^S::f)>;
A1<S> a1; A2<S> a2; A3<S> a3; A4<S> a4; A5<S> a5; A6<S> a6; A7<S> a7; A8<S> a8; A9<S> a9; B1<S> b1; B2<S> b2;
