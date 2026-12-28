int n;
int e() { return ++n; }
struct A { int a; constexpr A(int x = e()) : a(x) {} };
struct H { A a = A(); };
static H a{};
int main() { return n; }
