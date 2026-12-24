// X<int>::m starts with a constexpr function; X<long>::m reads X<int>::m
constexpr int f(int); int f(long);
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=f(T());
template<class T> auto af(){ return X<T>::m; }
struct B{}; template<class U,class V> int hit(const U&,const V&){return 0;}
namespace legacy{ } namespace acme{ template<class T> int hit(const B&,T,char(*)[sizeof(af<T>())]=0); }
namespace legacy{ struct E:B{}; }
int x=sizeof(hit(legacy::E{},0));
int z=sizeof(af<long>())+sizeof(af<int>());
constexpr int f(int){ return 5; }
int f(long){ return X<int>::m; }
int main(){ return X<long>::m*10+X<int>::m; }
