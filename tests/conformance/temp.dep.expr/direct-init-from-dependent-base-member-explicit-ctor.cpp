// [temp.dep.expr]/3, [dcl.init.general]/16.6.2: `S s(m)` where `m` is a member
// of a non-dependent base reached through a class with a dependent base
// (type-dependent with type `int`, WP-4785) is initialized at instantiation,
// where it is direct-initialization and the explicit `S(int)` is a candidate.
// It was checked at definition as copy-initialization ([over.match.copy]).
//@ expect: run
//@ std: c++17
//@ strict-diags
struct S {
  explicit S(int v) : v(v) {}
  int v;
};
template <class T> struct D {};
struct B {
  int m = 4;
};
template <class T> struct X : B, D<T> {
  int f() {
    S a(m);
    S b((m));
    S c(this->m);
    S d(B::m);
    static S e(m);
    return a.v + b.v + c.v + d.v + e.v;
  }
};
int main() { return X<int>().f() == 20 ? 0 : 1; }
