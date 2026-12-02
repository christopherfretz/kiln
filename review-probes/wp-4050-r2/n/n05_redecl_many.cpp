template<class F> constexpr int call(F f){return f();}
template<class T> int h(T, int x = call([]{return 1;}));
template<class T> int h(T, int x);
template<class T> inline int h(T, int x);
template<class T> inline int h(T, int x) { return x + call([]{return 10;}); }
int main(){ return h(1) == 11 ? 0 : 1; }
