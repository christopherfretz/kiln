constexpr int f(int);
static thread_local int v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
