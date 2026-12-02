template<class F> constexpr int call(F f){return f();}
struct B;
struct A { template<class T> friend int g(T, B*, int x); };
struct B { template<class T> friend int g(T, B*, int x) { return x*100 + call([]{return 10;}); } };
template<class T> int g(T, B*, int x = call([]{return 1;}));
int main(){ return g(1, (B*)nullptr) == 110 ? 0 : 1; }
