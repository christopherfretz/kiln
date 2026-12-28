// Used, not explicitly instantiated, before and after the function is defined.
constexpr int f(int);
template <class T> inline const int c = f(0);
int r1 = c<int>;
constexpr int f(int) { return __builtin_is_constant_evaluated() ? 30 : 55; }
int r2 = c<long>;
int main() { return c<int> + 2 * c<long>; }
