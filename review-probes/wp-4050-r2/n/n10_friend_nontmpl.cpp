template<class F> constexpr int call(F f){return f();}
struct S { friend int fs(S, int x = call([]{return 5;})) { return x*100 + call([]{return 50;}); } };
template<class U> struct Q { friend int fq(Q, int x = call([]{return 4;})) { return x*100 + call([]{return 40;}); } };
int main(){ return fs(S{}) + fq(Q<int>{}) + fq(Q<char>{}) == 550+440+440 ? 0 : 1; }
