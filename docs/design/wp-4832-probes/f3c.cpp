namespace A{template<class T>constexpr auto f(T){static_assert(sizeof(T)==0);return 1;}} namespace B{template<class T,class U>constexpr int f(T,U){return 2;}} using namespace A; using namespace B; 
template<class P> void use(){ auto q2 = &f<int>; }
template<class P> void use2(){ (void)&f<int>; }
template<class P> void use3(){ int(*p)(int,long) = &f<int>; }
