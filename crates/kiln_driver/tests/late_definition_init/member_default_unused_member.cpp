int n;
int e() { return ++n; }
struct G { int f = e(); };
struct W { static inline G a{}; };
int main() { return n; }
