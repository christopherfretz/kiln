struct M { int v;
__attribute__((target("default"))) bool operator==(long b) const { return false; }
__attribute__((target("avx2"))) bool operator==(long b) const { return false; } };
bool operator==(long b, const M& a) { return a.v == b; }
int main() { M a{1}; return 1 == a ? 7 : 50; }
