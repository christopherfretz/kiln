import m;
extern "C" int printf(const char*, ...);
int u1(); int u2(); int u3();
int main() { int a = u1(), b = u2(), c = u3(); printf("%d %d %d\n", a, b, c); return 0; }
