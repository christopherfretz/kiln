// [temp.dep.expr], [dcl.init.general]: a known same or derived type
// does not settle copy construction from a dependent member.
//@ std: c++17
//@ strict-diags
template<class T> struct D {};
struct S { S() = default; S(const S&) = delete; };
struct E : S {};
struct A { A() = default; explicit A(const A&) = default; };
struct B { S m; E e; A a; };
template<class T> struct X : B, D<T> {
  void f() {
    S direct(m);
    S copy = m;
    S base(e);
    A implicit = a;
  }
};
