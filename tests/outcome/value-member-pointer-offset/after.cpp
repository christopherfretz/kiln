struct A { int a[2]; };
struct B { int b; };
struct D : A, B {};
template <int D::*P> int f() { return 1; }
int g() { return f<static_cast<int D::*>(&B::b)>(); }
