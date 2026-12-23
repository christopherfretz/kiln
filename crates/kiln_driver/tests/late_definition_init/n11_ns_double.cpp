constexpr double f(int);
const double v = f(0);
constexpr double f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return (int)*&v; }
