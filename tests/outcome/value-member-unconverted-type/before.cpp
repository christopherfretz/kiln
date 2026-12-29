struct S { int x = 0; int y = 0; };
template <int S::*P> struct B;
void h(B<&S::y> *);
void g() { h(nullptr); }
