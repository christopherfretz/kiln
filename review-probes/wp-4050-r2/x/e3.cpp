template<class F> constexpr int call(F f){return f();}
template<class U> struct C { int f(int x = call([]{return 1;})); };
template<> int C<int>::f(int x) { return x + call([]{return 10;}); }
int main(){ return C<int>{}.f(); }
