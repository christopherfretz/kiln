// A lambda in the initializer calls a function defined between the two instantiations.
constexpr int f(int);
template <class T> int v = [] { return f(0); }();
template int v<int>;
constexpr int f(int) { return __builtin_is_constant_evaluated() ? 30 : 55; }
template int v<long>;
int main() { return v<int> + 2 * v<long>; }
