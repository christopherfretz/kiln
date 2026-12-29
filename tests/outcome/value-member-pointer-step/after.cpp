struct A { int a; };
struct E { int e; };
struct B : A, E {};
struct D : A, B {};
template <int D::*P> int f() { return 1; }
int g() { return f<static_cast<int D::*>(&E::e)>(); }
