template<class F> constexpr int call(F f){return f();}
template<class T, int N = call([]{return 3;})> inline int k(T, int x = call([]{return 1;})) { return N*100 + x*10 + call([]{return 5;}); }
int main(){ return k(1) == 315 ? 0 : 1; }
