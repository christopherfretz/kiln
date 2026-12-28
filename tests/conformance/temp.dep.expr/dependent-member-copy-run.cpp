// [temp.inst], [class.copy.ctor]: perform each copy once, including
// the copy of the base subobject of a derived member.
//@ std: c++17
//@ expect: run
//@ strict-diags
template<class T> struct D {};
struct S {
  int v = 7;
  S() = default;
  constexpr S(const S &s) : v(s.v + 1) {}
};
struct E : S {};
struct B { S m; E e; };
template<class T> struct X : B, D<T> {
  constexpr int f() {
    S direct(m);
    S copy = m;
    S base(e);
    return direct.v + copy.v + base.v;
  }
};
static_assert(X<int>{}.f() == 24);
int main() { return X<int>{}.f() != 24; }
