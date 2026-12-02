template<class F> constexpr int call(F f){return f();}
template<class U> struct C { template<class T> int g(T, int x = call([]{return 1;})); };
template<> template<> inline int C<int>::g<char>(char, int x) { return x + call([]{return 10;}); }
int main(){ return C<int>{}.g('a') == 11 ? 0 : 1; }
