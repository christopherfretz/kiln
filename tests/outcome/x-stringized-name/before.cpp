void log(const char*);
#define STR(x) #x
#define SHOW(x) (log(#x), x)
#define JOIN(a, b) a##b
namespace old { int f(); int g() { return 1; } }
int use() { return SHOW(old::g()); }
int pieces() { log("name " STR(old::g)); return 0; }
int written() { log("old::g"); return 0; }
int pasted() { return JOIN(1, 2); }
int same() { log(STR(kept)); return JOIN(4, 2); }
