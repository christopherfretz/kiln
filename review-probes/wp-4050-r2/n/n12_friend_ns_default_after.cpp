template<class F> constexpr int call(F f){return f();}
struct S { template<class T> friend int g(T, S*, int x); };
template<class T> inline int g(T, S*, int x = call([]{return 1;})) { return x*100 + call([]{return 10;}); }
int main(){ return g(1, (S*)nullptr) == 110 ? 0 : 1; }
