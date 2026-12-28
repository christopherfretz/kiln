int n;
int e() { return ++n; }
struct G { int f = e(); };
static G a[2]{};
int main() { return n; }
