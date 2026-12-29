void log(const char*);
#define STR(x) #x
#define SHOW(x) (log(#x), x)
#define JOIN(a, b) a##b
namespace app { int f(); int g() { return 1; } }
int use() { return SHOW(app::g()); }
int pieces() { log("name " STR(app::g)); return 0; }
int written() { log("app::g"); return 0; }
int pasted() { return JOIN(1, 3); }
int same() { log(STR(kept)); return JOIN(4, 2); }
