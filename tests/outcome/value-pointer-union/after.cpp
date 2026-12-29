union U { unsigned b; int a; };
struct T { U u; };
extern T t;
template <int * P> int f() { return 1; }
int g() { return f<&t.u.a>(); }
