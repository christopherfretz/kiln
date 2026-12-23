extern "C" int printf(const char *, ...);
extern const int v;
template <class T> const int m = v + 1;
template <class T> constexpr int f() { return __builtin_constant_p(m<T>) ? 1 : 4; }
constexpr int v = f<int>();
const int *use = &m<long>;
void show(const char *when) { printf("%s %d %d ", when, (int)(m<int>), (int)(m<long>)); }
struct Early { Early() { show("start"); } };
__attribute__((init_priority(101))) Early early;
int main() { show("main"); }
