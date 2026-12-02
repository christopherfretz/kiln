template<class F> constexpr int call(F f){return f();}
template<class U> struct C { static int f(int x = call([]{return 1;})); };
template<> constexpr int C<int>::f(int x) { return x + call([]{return 10;}); }
int main(){ return C<int>::f() == 11 ? 0 : 1; }
