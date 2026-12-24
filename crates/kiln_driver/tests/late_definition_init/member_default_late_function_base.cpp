constexpr int e();
struct B { int b = e(); };
struct D : B {};
static D a{};
constexpr int e() { return __builtin_is_constant_evaluated() ? 30 : 55; }
int main() { return a.b; }
