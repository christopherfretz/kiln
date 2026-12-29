struct T { unsigned a; int b; };
extern T t;
template <int & P> int f() { return 1; }
int g() { return f<t.b>(); }
