int n;
int e() { return ++n; }
struct G { int a, b = e(); };
struct H { int x; G y; };
static H a = {1, 2};
int main() { return n; }
