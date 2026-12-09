namespace A{ template<class T> int f(T) noexcept(T::nope) {return 1;} }
namespace B{ template<class T,class U> int f(T,U){return 2;} }
using namespace A; using namespace B;
int (*p)(int,long) = &f<int>;
template<class P> P use(){ P q = &f<int>; return q; }
auto x = use<int(*)(int,long)>();
