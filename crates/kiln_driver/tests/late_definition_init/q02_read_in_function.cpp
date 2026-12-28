constexpr int f(int);
int rd();
int early = rd();
extern const int w;
const int w = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int rd() { return w; }
int main() { return early; }
