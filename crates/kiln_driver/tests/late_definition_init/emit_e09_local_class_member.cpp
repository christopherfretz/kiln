constexpr int g();
int f() { struct L { int m() { static int s = g(); return s; } }; return L().m(); }
constexpr int g() { return 5; }
int main() { return f(); }
