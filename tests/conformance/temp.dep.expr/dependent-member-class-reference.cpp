// [temp.dep.expr], [dcl.init.ref]: S is incomplete when f is defined.
// Binding the reference to the converted temporary must wait for X<int>::f.
//@ std: c++17
//@ expect: run
//@ stdout: 7
//@ strict-diags
extern "C" int printf(const char*, ...);
template<class T> struct D {};
struct S;
struct B { int m = 7; };
void use(const S&);
template<class T> struct X : B, D<T> {
  void f() {
    const S &r(m);
    use(r);
  }
};
struct S {
  int v;
  S(int x) : v(x) {}
};
void use(const S &s) { printf("%d\n", s.v); }
int main() { X<int>{}.f(); }
