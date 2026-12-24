constexpr int e();
struct G { int a, b = e(); };
struct H { int x; G y; };
static H a = {1, 2};
constexpr int e() { return __builtin_is_constant_evaluated() ? 30 : 55; }
int main() { return a.y.b; }
