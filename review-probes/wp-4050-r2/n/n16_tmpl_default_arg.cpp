template<class F> constexpr int call(F f){return f();}
template<class T, int N = call([]{return 3;})> inline int k(T, int x = call([]{return 1;})) { return N*100 + x*10 + call([]{return 5;}); }
template<class U> struct C { template<class T, int N = call([]{return 4;})> int m(T, int x = call([]{return 2;})) { return N*100 + x*10 + call([]{return 6;}); } };
template<class T = decltype([]{}), class U = int> inline int z(U x = call([]{return 7;})) { return x; }
int main(){ return k(1) + C<int>{}.m(1) + z() == 315 + 426 + 7 ? 0 : 1; }
