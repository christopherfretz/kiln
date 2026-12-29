void m(int x __attribute__((maybe_undef)));
void g(int a) { m(a); }
void m(int x);
