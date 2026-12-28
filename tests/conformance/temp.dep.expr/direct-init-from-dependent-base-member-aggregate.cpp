// [dcl.init.general], [temp.dep.expr]: parenthesized aggregate
// initialization is also decided at instantiation, without a converting
// constructor. A trivial aggregate still gets the unused-variable warning.
//@ expect: run
//@ std: c++20
//@ args: -Wunused-variable
//@ strict-diags
//@ diag: 15:7 warning "unused variable 'unused'"
struct A { int v; };
struct B { int m = 7; };
template<class T> struct D {};
template<class T> struct X : B, D<T> {
  int g() {
    A a(m);
    A unused(m);
    return a.v;
  }
};
int main() { return X<int>{}.g() == 7 ? 0 : 1; }
