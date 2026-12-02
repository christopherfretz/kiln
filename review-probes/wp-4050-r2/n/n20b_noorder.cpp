template<class F> constexpr int call(F f){return f();}
template<class T> constexpr int h(T, int x = call([]{return 1;})) { return x + call([]{return 10;}); }
int g(int v) { return h(v); }
int main(){ return g(1) == 11 ? 0 : 1; }
