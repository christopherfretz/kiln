int n;
int e() { return ++n; }
struct G { int f = e(); };
static const G &a = G{};
int main() { return n; }
