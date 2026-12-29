struct B { unsigned x = 0; int y = 0; };
struct D : B {};
template <int B::*P> int f() { return 1; }
int g() { return f<&D::y>(); }
