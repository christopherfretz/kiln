// [class.member.lookup]/6, [temp.pre]: a member variable template is always
// static, so finding it in multiple base-class subobjects of the same type is
// not ambiguous.
//@ expect: compile-ok
//@ strict-diags
struct B { template<class T> static constexpr int v = 1; };
struct D1 : B {};
struct D2 : B {};
struct E : D1, D2 {
  int f() { return v<int>; }
  template<class T> int g() { return v<T>; }
};
int u() { return E::v<char>; }
int u2(E e) { return e.v<int> + e.f() + e.g<long>(); }
static_assert(E::v<int> == 1);
