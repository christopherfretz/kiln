template<class F> constexpr int call(F f){return f();}
template<class U> struct R { template<class T> friend int fr(T, R, int x = call([]{return 3;})) { return x*100 + call([]{return 30;}); } };
int main(){ return fr(1, R<int>{}) + fr('a', R<int>{}) + fr(1, R<char>{}) + fr(1L, R<long>{}) == 1320 ? 0 : 1; }
