template<class F> constexpr int call(F f){return f();}
template<class U> struct C { int f(int x = call([]{return 1;})); };
template<> inline int C<int>::f(int x);
int u(){ return C<int>{}.f(); }
template<> inline int C<int>::f(int x) { return x + call([]{return 10;}); }
int main(){ return u() == 11 && C<int>{}.f() == 11 ? 0 : 1; }
