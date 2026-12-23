struct M { int v; };
template <class T> bool operator==(const M& a, T b) { return a.v == b; }
template <> __attribute__((target("default"))) bool operator==(const M& a, int b) { return a.v == b; }
template <> __attribute__((target("avx2"))) bool operator==(const M& a, int b) { return a.v == b; }
int main() { M a{1}; return 1 == a ? 7 : 50; }
