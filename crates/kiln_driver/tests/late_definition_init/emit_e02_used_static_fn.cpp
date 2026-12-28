constexpr int g();
[[gnu::used]] static int f() { static int s = g(); return s; }
constexpr int g() { return 5; }
int main() { return f(); }
