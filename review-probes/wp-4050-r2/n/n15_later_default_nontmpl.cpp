template<class F> constexpr int call(F f){return f();}
inline int f(int x);
inline int f(int x = call([]{return 1;}));
inline int f(int x) { return x + call([]{return 10;}); }
struct S { int m(int); };
inline int S::m(int x = call([]{return 2;})) { return x + call([]{return 20;}); }
int main(){ return f() + S{}.m() == 11 + 22 ? 0 : 1; }
