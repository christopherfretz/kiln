template<class F> constexpr int call(F f){return f();}
template<class T = decltype([]{}), class U = int> inline int z(U x = call([]{return 7;})) { return x + call([]{return 70;}); }
int main(){ return z() == 77 ? 0 : 1; }
