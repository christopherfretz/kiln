namespace n { constexpr int f(int); int g(){ static const int v=f(0); return v; } constexpr int f(int x){ return __builtin_is_constant_evaluated()?30:55; } } int main(){ return n::g(); }
