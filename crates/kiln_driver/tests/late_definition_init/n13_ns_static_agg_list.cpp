constexpr int f(int);
struct A{int a,b;}; static A v = {f(0), 0};
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v.a; }
