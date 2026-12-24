int n;
int e() { return ++n; }
struct G { int f = e(); };
inline G a{};
int main() { return n; }
