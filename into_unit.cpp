// P's open #pragma pack must not change the unit's own class: prints "5 8".
extern "C" int printf(const char *, ...);
import P;
struct U { char a; int b; };
int main() { printf("%d %d\n", (int)sizeof(T), (int)sizeof(U)); }
