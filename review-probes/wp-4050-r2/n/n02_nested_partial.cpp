template<class F> constexpr int call(F f){return f();}
template<class A> struct O { struct I { int f(int x = call([]{return 1;})); }; };
template<> inline int O<int>::I::f(int x) { return x + call([]{return 10;}); }
int main(){ return O<int>::I{}.f() == 11 ? 0 : 1; }
