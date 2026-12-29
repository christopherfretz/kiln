namespace app {
struct K { int f(); ~K(); };
}
int app::K::f() { return 1; }
app::K::~K() {}
int use() { app::K k; return k.f(); }
