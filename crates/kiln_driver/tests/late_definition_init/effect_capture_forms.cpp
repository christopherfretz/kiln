// Every variable whose initializer captures the result of a call starts at
// run time, and is emitted though nothing uses it.
constexpr int f();
int sum = 0;
inline int add(int x) { return sum += x; }
static auto l1 = [x = add(1)] { return x; };
inline auto l2 = [x = add(2)] { return x; };
struct A {
  static inline auto l3 = [x = add(4)] { return x; };
};
template <class T> struct B {
  static inline auto l4 = [x = f()] { return x; };
};
template struct B<int>;
constexpr int f() { return __builtin_is_constant_evaluated() ? 8 : 16; }
int main() { return sum + B<int>::l4(); }
