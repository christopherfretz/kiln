namespace n { struct M {};
__attribute__((target("default"))) int f(M, char*);
__attribute__((target("avx2"))) int f(M, char*); }
int f(n::M, int) { return 7; }
int main() { return f(n::M{}, 1); }
