void m(int x __attribute__((maybe_undef)));
void m(int x);
void g(int a) { m(a); }
