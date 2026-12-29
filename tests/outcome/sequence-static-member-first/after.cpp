inline int h() { return 1; }
inline int f() { return h(); }
struct S { static int x; };
int g() { return h(); }
int S::x = f();
