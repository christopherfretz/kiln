extern "C" int printf(const char *, ...);
enum E { A, B = ((E *)0 == nullptr), C = 1LL << 40 };
int main() { constexpr E x = C; constexpr E y[2] = {C, A}; E arr[3] = {C, C, C}; E *p = new E[3]{C, C, C};
  printf("%d %d %d %d %d %d\n", (int)(x == C), (int)((long long)x == 1LL << 40), (int)(y[0] == C), (int)(arr[1] == C), (int)(p[2] == C), (int)((char *)(arr + 1) - (char *)arr)); }
