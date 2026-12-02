template<class F> constexpr int call(F f){return f();}
template<class A> struct O { template<class B> struct I { int f(int x = call([]{return 1;})); }; };
template<> template<> inline int O<int>::I<int>::f(int x) { return x + call([]{return 10;}); }
int main(){ return O<int>::I<int>{}.f() == 11 ? 0 : 1; }
