// The module of out-of-line-lookup-past-export-block-*.cpp.
export module past_block;
namespace M { inline int g(double) { return 2; } struct R { int v = 2; }; }
namespace IM { export constexpr int k(double) { return 2; } }
export {
struct S { int f(); int in_unit(); template <class T> int t(T); struct N; };
template <class T> struct P { int f(T); };
inline int g(int) { return 1; }
extern "C++" { struct Q { int f(); }; }
namespace inside { int f(); }
constexpr int k(int) { return 1; }
struct A { static const int n; template <int I = 0> static constexpr int c(); };
}
using namespace M;
using namespace IM;
int S::f() { return g(1.5); }
extern "C++" { int Q::f() { return g(1.5); } }
int inside::f() { return g(1.5); }
struct S::N { int f() { return g(1.5); } };
template <class T> int S::t(T) { return g(1.5); }
template <class T> int P<T>::f(T) { return g(1.5); }
export inline constexpr int from_k = k(1.5);
template <int I> constexpr int A::c() { return k(1.5) + I; }
