void h();
template <void (*P)()> int f() { return 1; }
int g() { return f<&h>(); }
