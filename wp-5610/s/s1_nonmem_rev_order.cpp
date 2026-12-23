// oper.rs add_reversed: the default version's reversed candidate gets its sequences swapped by the skipped version
struct M { int v; };
__attribute__((target("default"))) bool operator==(const M& a, long b) { return false; }
__attribute__((target("avx2"))) bool operator==(const M& a, long b) { return false; }
bool operator==(long b, const M& a) { return a.v == b; }
int main() { M a{1}; return 1 == a ? 7 : 50; }
