constexpr int f(int);
template<class T> int t(){ const int v=f(0); return +v; }
int early(){ return sizeof(t<int>())+0; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>(); }
