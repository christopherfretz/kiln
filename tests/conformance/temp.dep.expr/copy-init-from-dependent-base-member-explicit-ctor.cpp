// [temp.dep.expr], [over.match.copy]: defer the conversion until g is
// instantiated, but keep copy-initialization's exclusion of explicit S(int).
//@ expect: compile-fail
//@ std: c++17
//@ diag: 12:16 error "no viable conversion from 'int' to 'S'"
//@ diag: 14:22 note "in instantiation of member function 'X<int>::g' requested here"
//@ diag: 8:21 note "explicit constructor is not a candidate"
struct S { explicit S(int); };
struct B { int m; };
template<class T> struct D {};
template<class T> struct X : B, D<T> {
  void g() { S s = m; }
};
void f(X<int> x) { x.g(); }
