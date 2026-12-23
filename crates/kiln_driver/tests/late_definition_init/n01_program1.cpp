constexpr int f();
int v = f();
constexpr int f() { return 1; }
int main() { return v; }
