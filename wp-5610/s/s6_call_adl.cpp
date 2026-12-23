// call.rs: the skipped version found by ADL marks the ordinary function as found by ADL
namespace n { struct M {};
__attribute__((target("avx2"))) int f(M, char*);
__attribute__((target("default"))) int f(M, char*);
__attribute__((target("default"))) int f(M, char*) { return 50; }
__attribute__((target("avx2"))) int f(M, char*) { return 50; } }
int f(n::M, int) { return 7; }
int main() { return f(n::M{}, 1); }
