template<class F> constexpr int call(F f){return f();}
template<class U> struct C { int v; C(int x = call([]{return 1;})); };
template<> inline C<int>::C(int x) : v(x + call([]{return 10;})) {}
int main(){ C<int> c; return c.v == 11 ? 0 : 1; }
