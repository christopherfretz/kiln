inline int h() { return 1; }
inline int f() { return h(); }
struct S { static int x; };
int S::x = f();
int g() { return h(); }
