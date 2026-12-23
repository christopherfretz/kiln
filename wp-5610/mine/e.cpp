struct A { int v; };
__attribute__((target("avx2"))) bool operator==(A, int) { return true; }
__attribute__((target("default"))) bool operator==(A, int) { return true; }
int main() { A a{}; return 1 == a ? 7 : 50; }
