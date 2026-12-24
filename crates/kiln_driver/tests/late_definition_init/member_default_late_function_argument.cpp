constexpr int e();
struct A { int a; constexpr A(int x = e()) : a(x) {} };
struct H { A a = A(); };
static H a{};
constexpr int e() { return __builtin_is_constant_evaluated() ? 30 : 55; }
int main() { return a.a.a; }
