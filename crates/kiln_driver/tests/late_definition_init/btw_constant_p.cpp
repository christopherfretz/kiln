// Constant both times, with another value: the operand is constant once the function is defined.
constexpr int f(int);
template <class T> int v = __builtin_constant_p(f(0)) ? 1 : 2;
template int v<int>;
constexpr int f(int) { return __builtin_is_constant_evaluated() ? 30 : 55; }
template int v<long>;
int main() { return v<int> + 4 * v<long>; }
