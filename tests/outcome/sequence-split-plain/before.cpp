namespace n {
struct K { ~K(); };
K::~K() {}
inline int h() { return 1; }
int x = h();
int a() { K k; return h(); }
int b() { return a(); }
}
