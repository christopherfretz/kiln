constexpr int f(int);
struct C{ int s(){ static int v=f(0); return v; } };
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return C{}.s(); }
