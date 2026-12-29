struct A { int a[2]; };
struct B { int b; };
struct D : A, B {};
struct S { int D::*p; };
template <S V> int f() { return 1; }
int g() { return f<S{static_cast<int D::*>(&B::b)}>(); }
