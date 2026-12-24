int n;
int e() { return ++n; }
struct G { int f = e(); };
struct H { G g; };
static H a{};
int main() { return n; }
