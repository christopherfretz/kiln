namespace n { constexpr int f(int); extern const int v; const int v=f(0); constexpr int f(int x){ return __builtin_is_constant_evaluated()?30:55; } } int main(){ return n::v; }
