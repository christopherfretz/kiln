constexpr int f(int);
template<class T> auto sl(){ static const int v=f(T()); return v; }
struct B{}; template<class U,class V> int hit(const U&,const V&){return 0;}
namespace legacy{ } namespace acme{ template<class T> int hit(const B&,T,char(*)[sizeof(sl<T>())]=0); }
