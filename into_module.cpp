// The unit's open #pragma pack must not change M's class: prints "8 8".
extern "C" int printf(const char *, ...);
#pragma pack(1)
import M;
int main() { printf("%d %d\n", (int)sizeof(S), size_in_m()); }
