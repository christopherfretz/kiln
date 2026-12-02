// [temp.explicit]/10, [temp.expl.spec]/2 (WP-3987).
// An extern instantiation suppresses the virtual method's definition.
// Constructing the class-scope specialization still emits its vtable.
template<class A> struct O {
  template<class T> struct I {};
  template<> struct I<int> {
    virtual A f() { return A(2); }
  };
};
extern template struct O<short>;
int h() { O<short>::I<int> one; return one.f(); }
