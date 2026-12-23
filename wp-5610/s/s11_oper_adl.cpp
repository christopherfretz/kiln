// a version found by ADL after an ordinary operator
namespace n { struct M { int v; };
__attribute__((target("avx2"))) bool operator==(M, char*);
__attribute__((target("default"))) bool operator==(M, char*); }
bool operator==(const n::M& a, long b) { return a.v == b; }
int main() { n::M a{1}; return (a == 1) && (1 == a) ? 7 : 50; }
