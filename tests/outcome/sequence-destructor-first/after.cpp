inline int h() { return 1; }
inline int f() { return h(); }
struct D { ~D() { f(); } };
int g() { return h(); }
void a() { D d; }
