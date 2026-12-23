enum class E{a,b};
namespace N { enum class F{c,d}; struct S { enum class G{g}; }; }
template<class T> int h(E e){ using enum E; return e==a; }
int k(E e){ using enum E; return e==a; }
template<class T> int h2(N::F f){ using enum N::F; return f==c; }
int k2(N::F f){ using enum N::F; return f==c; }
using enum N::F;
struct C { using enum N::S::G; using enum ::E; };
template<class T> struct CT { using enum N::F; int m() { return (int)c; } };
int use = h<int>(E::a) + h2<int>(N::F::c) + CT<int>().m();
