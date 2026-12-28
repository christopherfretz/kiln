constexpr int f(int);
extern const int w;
int early = w;
const int w = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return early; }
