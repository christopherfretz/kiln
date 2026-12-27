// The templates of p3-member-qualifier-array-object-pch-run.cpp.
namespace N {}
struct S {};
template <class T> struct C : T {
  int f() { C a[1]; return a->A::m(); }
  int second() { C a[1]; return a->N::Q::m(); }
  int g() { return 1; }
  template <int I> int h() {
    C a[1];
    if constexpr (I)
      return a->A::m() + a->N::Q::m() + a->S::Q::m();
    else
      return 2;
  }
  int r() { return requires(C (&a)[1]) { a->A::m(); } ? 9 : 4; }
  int r2() { return requires(C (&a)[1]) { a->N::Q::m(); } ? 9 : 5; }
  int r3() { return requires(C (&a)[1]) { a->S::Q::m(); } ? 9 : 6; }
};
