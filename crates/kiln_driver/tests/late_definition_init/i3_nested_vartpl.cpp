// `f<int>` asks for m<int> while `v` is being initialized: a variable template.
// The verdict on m<int> is taken at its instantiation there: no constant. Its storage is folded again: data, which clang starts (WP-5804).
extern const int v;
template <class T> const int m = v + 1;
template <class T> constexpr int f() { return __builtin_constant_p(m<T>) ? 1 : 4; }
constexpr int v = f<int>();
const int *use = &m<long>;
int a, b;
struct Early { Early() { a = (int)m<int>; b = (int)m<long>; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return 10 * a + b; }
