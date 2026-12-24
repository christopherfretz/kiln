constexpr int g(); int r;
[[gnu::constructor]] static void f() { static int s = g(); r = s; }
constexpr int g() { return 5; }
int main() { return r; }
