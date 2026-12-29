template<int> struct A { __attribute__((always_inline)) void f() {} };
extern template struct A<0>;
template<int> void m(A<0>& a) { a.f(); }
void g2(A<0>& a) { a.f(); }
void g1(A<0>& a) { m<0>(a); }
