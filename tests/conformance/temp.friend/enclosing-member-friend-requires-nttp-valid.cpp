// [temp.over.link]/6, [temp.friend]/1, [temp.constr.decl]: an unqualified
// friend class template targeting an enclosing class template's member class
// template whose requires-clause constrains its own non-type template
// parameter (`requires (v > 0)`) matches In's requires-clause and grants
// friendship (WP-3782).
//@ expect: compile-ok

template <class T> struct O {
  template <int v> requires (v > 0) struct In;
  template <class V> struct S {
    template <int v> requires (v > 0) friend struct In;
  private:
    int secret = 42;
  };
  template <int v> requires (v > 0) struct In {
    template <class V> static int read(const S<V>& s) { return s.secret; }
  };
};
O<int>::S<long> s;
int check() { return O<int>::In<1>::read(s); }
