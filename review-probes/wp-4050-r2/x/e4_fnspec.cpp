template<class F> constexpr int call(F f){return f();}
template<class T> int f(T, int x = call([]{return 1;}));
template<> int f<int>(int, int x) { return x + call([]{return 10;}); }
int main(){ return f(1); }
