template<class F> constexpr int call(F f){return f();}
template<class U> struct C { template<class T, int N = call([]{return 4;})> int m(T, int x = call([]{return 2;})) { return N*100 + x*10 + call([]{return 6;}); } };
int main(){ return C<int>{}.m(1) == 426 ? 0 : 1; }
