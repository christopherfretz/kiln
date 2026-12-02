template<class F> constexpr int call(F f){return f();}
template<class T> constexpr int h(T, int x = call([]{return 1;})) { return x + call([]{return 10;}); }
constexpr int a = h(1, 5);
int g(int v) { return h(v); }
int main(){ return a == 15 && g(1) == 11 ? 0 : 1; }
