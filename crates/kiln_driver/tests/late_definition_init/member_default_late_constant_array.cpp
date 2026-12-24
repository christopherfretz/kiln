extern const int k;
constexpr int id(int x) { return __builtin_is_constant_evaluated() ? x : x + 25; }
struct G { int f = id(k); };
static G a[2]{};
const int k = 30;
int main() { return a[1].f; }
