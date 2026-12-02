template<class F> constexpr int call(F f){return f();}
template<class T> inline int lf(T) { struct L { int g(int x = call([]{return 1;})) { return x + call([]{return 10;}); } }; return L{}.g() + call([]{return 100;}); }
inline int lg() { struct L { int g(int x = call([]{return 1;})) { return x + call([]{return 10;}); } }; return L{}.g(); }
int main(){ return lf(1) + lg() == 111 + 11 ? 0 : 1; }
