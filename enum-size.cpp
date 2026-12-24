extern "C" int printf(const char *, ...);
enum E { A, B = ((E *)0 == nullptr), C = 1LL << 40 };
enum F { FA, FB, FC = 1LL << 40 };
constexpr E x = C;
constexpr bool eq = x == C;
struct S { char c; E e; };
int main() { E v = C; printf("%d %d %d %d %d | control %d %d\n", (int)sizeof(E), (int)sizeof(E[3]), (int)eq, (int)sizeof(S), (int)((long long)v == 1LL << 40), (int)sizeof(F), (int)sizeof(F[3])); }
