template<class F> constexpr int call(F f){return f();}
template<class T> inline int f(T, int x = call([]{return 1;}));
template<> inline int f<int>(int, int x);
int u(){ return f(1); }
template<> inline int f<int>(int, int x) { return x + call([]{return 10;}); }
int main(){ return u() == 11 && f(1) == 11 ? 0 : 1; }
