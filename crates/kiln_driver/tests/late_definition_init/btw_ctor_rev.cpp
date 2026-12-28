// A constexpr constructor defined between two instantiations of the variable it initializes.
constexpr int f() { return __builtin_is_constant_evaluated() ? 30 : 55; }
struct S { int a; constexpr S(int); ~S(); };
template <class T> S v(1);
template S v<long>;
constexpr S::S(int) : a(f()) {}
S::~S() {}
template S v<int>;
int main() { return v<int>.a + 2 * v<long>.a; }
