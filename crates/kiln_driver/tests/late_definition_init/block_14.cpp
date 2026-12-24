namespace N { constexpr int f(int); int z=f(0); }
constexpr int N::f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return N::z; }
