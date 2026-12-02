template<class F> constexpr int call(F f){return f();}
template<class U> struct C { template<class T> int g(T, int x = call([]{return 1;})); };
template<class U> template<class T> inline int C<U>::g(T, int x) { return x + call([]{return 10;}); }
int main(){ return C<int>{}.g('a') == 11 ? 0 : 1; }
