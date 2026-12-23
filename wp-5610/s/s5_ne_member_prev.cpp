// a member version skipped after a non-member's reversed candidate: relabelled as not rewritten
struct M { int v; 
__attribute__((target("default"))) bool operator==(char*) const { return false; }
__attribute__((target("avx2"))) bool operator==(char*) const { return false; } };
bool operator==(const M& a, long b) { return a.v == b; }
bool operator==(long b, const M& a) { return false; }
int main() { M a{1}; return a == 1L ? 7 : 50; }
