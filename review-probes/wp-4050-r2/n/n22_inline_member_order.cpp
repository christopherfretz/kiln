template<class F> constexpr int call(F f){return f();}
template<class U> struct C { int f(int x = call([]{return 1;})) { return x + call([]{return 10;}); } };
template<class U> struct D { int f(int x = call([]{return 1;})); };
template<class U> inline int D<U>::f(int x) { return x + call([]{return 10;}); }
template struct D<int>;
int g() { return C<int>{}.f() + D<int>{}.f(); }
int main(){ return g() == 22 ? 0 : 1; }
