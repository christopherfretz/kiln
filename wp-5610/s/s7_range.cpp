namespace n { struct M { int a[2] = {3, 4}; };
__attribute__((target("avx2"))) int* begin(M& m) { return m.a; }
__attribute__((target("default"))) int* begin(M& m) { return m.a; }
__attribute__((target("avx2"))) int* end(M& m) { return m.a + 2; }
__attribute__((target("default"))) int* end(M& m) { return m.a + 2; } }
int main() { n::M m; int s = 0; for (int x : m) s += x; return s; }
