namespace q {
inline namespace v { extern int x[]; }
using v::x;
inline namespace v { extern int x[3]; }
int s = sizeof(x);
inline namespace v { int x[3]; }
}
int main() { return __builtin_printf("sizeof=%d\n", q::s) < 0; }
