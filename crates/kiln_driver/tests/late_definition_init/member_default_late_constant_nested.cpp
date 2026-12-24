extern const int k;
constexpr int id(int x) { return __builtin_is_constant_evaluated() ? x : x + 25; }
struct G { int f = id(k); };
struct H { G g; };
static H a{};
const int k = 30;
int main() { return a.g.f; }
