constexpr int e();
struct G { int f = e(); };
struct H { G g; };
static H a{};
constexpr int e() { return __builtin_is_constant_evaluated() ? 30 : 55; }
int main() { return a.g.f; }
