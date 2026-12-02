// [temp.explicit]/10, [temp.expl.spec]/2 (CWG 727, WP-3987).
// The definition emits the specialized member class's method and
// static data member. An extern instantiation emits only declarations.
template<class A> struct O {
  template<class T> struct I {};
  template<> struct I<int> {
    A g() { return A(2); }
    inline static A s = A(3);
  };
};
template struct O<char>;
extern template struct O<short>;
short use(O<short>::I<int>& i) { return i.g() + i.s; }
