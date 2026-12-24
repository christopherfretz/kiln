extern "C" int printf(const char *, ...);
constexpr int e(); struct G { int f = e(); };
const int a = e();
static const G g{};
constexpr int e() { return 7; }
template <int N> struct W { static constexpr int v = N; };
int main() { int arr[a]; printf("%d %d %d\n", (int)sizeof(arr), __builtin_constant_p(a), __builtin_constant_p(g.f)); }
