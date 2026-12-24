namespace q {
inline namespace v { int f(int, int); int f(long); }
using v::f;
inline namespace v { int f(int, int = 5); }
int s = f(0);
inline namespace v { int f(int, int) { return 1; } int f(long) { return 2; } }
}
int main() { return __builtin_printf("f(0)=%d\n", q::s) < 0; }
