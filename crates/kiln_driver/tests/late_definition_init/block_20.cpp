constexpr int f(int); struct P{int a,b;}; static P p={f(0),1}; inline P i={f(0),1}; template<class T> P t={f(0),1}; template P t<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return p.a+i.a+t<int>.a==165; }
