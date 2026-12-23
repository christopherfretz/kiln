struct M { int v; };
__attribute__((target("default"))) bool operator==(const M& a, const M& b) { return a.v == b.v; }
__attribute__((target("avx2"))) bool operator==(const M& a, const M& b) { return a.v == b.v; }
struct L { M m; bool operator==(const L&) const = default; friend bool operator<(const L&, const L&); };
int main() { M a{1}, b{1}; L x{{1}}, y{{2}}; return a == b && x != y ? 7 : 50; }
