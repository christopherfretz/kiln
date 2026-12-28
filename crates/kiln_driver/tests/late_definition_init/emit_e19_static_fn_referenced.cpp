constexpr int g();
static int f();
int early() { return f(); }
static int f() { static int s = g(); return s; }
constexpr int g() { return 5; }
int main() { return f(); }
