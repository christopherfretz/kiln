// [temp.explicit]/10, [temp.expl.spec]/2 (WP-3987).
// Completing the nested class before the enclosing extern instantiation
// keeps its own vtable while its virtual method remains external.
template<class A> struct O {
  template<class T> struct I {};
  template<> struct I<int> {
    struct N { virtual A f() { return A(1); } };
  };
};
static_assert(sizeof(O<short>::I<int>::N) > 0);
extern template struct O<short>;
int h() { O<short>::I<int>::N one; return one.f(); }
