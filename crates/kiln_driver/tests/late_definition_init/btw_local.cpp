// A static local, instantiated before and after the function its initializer calls is defined.
constexpr int f(int);
template <class T> int g() { static int a = f(0); return a; }
template int g<int>();
constexpr int f(int) { return __builtin_is_constant_evaluated() ? 30 : 55; }
template int g<long>();
int main() { return g<int>() + 2 * g<long>(); }
