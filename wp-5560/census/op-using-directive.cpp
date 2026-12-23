using info = decltype(^^int);
namespace n { int f(); int v; struct T { }; namespace in { int k; } template<class T> struct CT { }; template<class T> concept C = true; enum { e }; inline namespace i { int g(); } }
using namespace n;
constexpr info a1 = ^^f;     int c1 = f();
constexpr info a2 = ^^v;     int c2 = v;
constexpr info a3 = ^^T;     T c3;
constexpr info a4 = ^^in;    int c4 = in::k;
constexpr info a5 = ^^CT;    CT<int> c5;
constexpr info a6 = ^^C;     bool c6 = C<int>;
constexpr info a7 = ^^e;     int c7 = e;
constexpr info a8 = ^^g;     int c8 = g();
constexpr info a9 = ^^n::g;  int c9 = n::g();
