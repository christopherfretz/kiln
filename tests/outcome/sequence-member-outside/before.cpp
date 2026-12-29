namespace old {
struct K { int f(); ~K(); };
}
int old::K::f() { return 1; }
old::K::~K() {}
int use() { old::K k; return k.f(); }
