union U { int a; unsigned b; };
struct T { U u; };
extern T t;
template <int * P> int f() { return 1; }
int g() { return f<&t.u.a>(); }
