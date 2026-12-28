int n;
int e() { return ++n; }
struct B { int b = e(); };
struct D : B {};
static D a{};
int main() { return n; }
