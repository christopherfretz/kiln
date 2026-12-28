int n;
int e() { return ++n; }
struct G { int f = e(); };
static G a{};
int main() { return n; }
