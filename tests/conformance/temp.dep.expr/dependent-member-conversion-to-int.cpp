// [temp.dep.expr], [dcl.init.general]: a class source alone suffices
// to defer conversion. The function is never instantiated.
//@ std: c++17
//@ strict-diags
template<class T> struct D {};
struct U {};
struct B { U m; };
template<class T> struct X : B, D<T> {
  void f() { int k = m; }
};
int main() {}
