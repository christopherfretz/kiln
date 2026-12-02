template<class F> constexpr int call(F f){return f();}
struct S { template<class T> friend int ft(T, S, int x = call([]{return 2;})) { return x + call([]{return 20;}); } };
template<class U> struct R { template<class T> friend constexpr int fr(T, R, int x = call([]{return 3;})) { return x; } };
template<class U> struct Q { friend constexpr int fq(Q, int x = call([]{return 4;})) { return x + call([]{return 40;}); } };
int u(){ return ft(1, S{}) + fr(1, R<int>{}) + fq(Q<int>{}); }
