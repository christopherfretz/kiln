template <class A> struct O {
  template <class T> struct I {};
  template <> struct I<int> {
    struct N {
      virtual A f() { return A(1); }
    };
  };
};
static_assert(sizeof(O<short>::I<int>::N) > 0);
