// [temp.over.link]/6, [temp.friend]/1, [temp.constr.decl]: an unqualified
// friend class template targeting an enclosing class template's member class
// template whose requires-clause names the enclosing class template's
// parameter T matches In's requires-clause and grants friendship (WP-3782).
//@ expect: compile-ok

template <class T, class U> concept Same = __is_same(T, U);
template <class T> struct O {
  template <class U> requires Same<U, T> struct In;
  template <class W> struct S {
    template <class U> requires Same<U, T> friend struct In;
  private:
    int secret = 11;
  };
  template <class U> requires Same<U, T> struct In {
    template <class W> static int read(const S<W>& s) { return s.secret; }
  };
};
O<int>::S<int> a;
int check() { return O<int>::In<int>::read(a); }
