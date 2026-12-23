struct M { int v;
__attribute__((target("avx2"))) bool operator==(int b) const { return v == b; }
__attribute__((target("default"))) bool operator==(int b) const { return v == b; } };
int main() { M a{1}; return 1 == a ? 7 : 50; }
