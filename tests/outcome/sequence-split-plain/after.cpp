namespace n {
struct K { ~K(); };
K::~K() {}
inline int h() { return 1; }
}
namespace n {
int x = h();
int a() { K k; return h(); }
}
namespace n {
int b() { return a(); }
}
