inline int h() { return 1; }
inline int f() { return h(); }
struct D { ~D() { f(); } };
void a() { D d; }
int g() { return h(); }
