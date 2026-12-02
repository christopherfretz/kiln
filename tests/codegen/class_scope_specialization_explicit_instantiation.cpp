// [temp.explicit]/10, [temp.expl.spec]/2 (CWG 727, WP-3987).
// The definition emits the specialized member class's method and
// static data member. An extern instantiation emits only declarations.
template<class A> struct O {
  template<class T> struct I {};
  template<> struct I<int> {
    struct N { A h() { return A(4); } };
    A g() { return A(2); }
    inline static A s = A(3);
    template<class B> B member_template() { return B(5); }
  };
};
template struct O<char>;
extern template struct O<short>;
short use(O<short>::I<int>& i, O<short>::I<int>::N& n) {
  return i.g() + i.s + n.h();
}
