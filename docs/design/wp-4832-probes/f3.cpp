namespace A{template<class T>constexpr auto f(T){static_assert(sizeof(T)==0);return 1;}} namespace B{template<class T,class U>constexpr int f(T,U){return 2;}} using namespace A; using namespace B; template<class P>constexpr P use(){P p=&f<int>;return p;} static_assert(use<int(*)(int,long)>()(1,2L)==2);
constexpr int (*q)(int,long) = &f<int>;
