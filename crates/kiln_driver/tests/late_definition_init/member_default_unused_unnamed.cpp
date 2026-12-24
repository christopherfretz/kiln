int n;
int e() { return ++n; }
struct G { int f = e(); };
namespace { G a{}; }
int main() { return n; }
