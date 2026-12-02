template<class F> constexpr int call(F f){return f();}
template<class T> inline int f(T, int x = call([]{return 1;})) { return x + call([]{return 10;}); }
template<> inline int f<int>(int, int x) { return x + call([]{return 20;}) + call([]{return 30;}); }
int main(){ return f(1) + f('a') == 51 + 11 ? 0 : 1; }
