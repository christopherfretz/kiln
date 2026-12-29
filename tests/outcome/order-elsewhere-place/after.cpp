template<int> struct A { void f() {} };
void g(A<0>& a) { a.f(); }
extern template struct A<0>;
