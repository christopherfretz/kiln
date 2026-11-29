// [temp.over.link]/6, [temp.friend]/1, [temp.constr.decl]: an unqualified
// friend class template targeting an enclosing class template's member class
// template whose requires-clause names the concrete type int matching O<int>'s
// argument T = int is accepted at instantiation and grants friendship (WP-3782).
//@ expect: compile-ok

template <class T, class U> concept Same = __is_same(T, U);
template <class T> struct O {
  template <class U> requires Same<U, T> struct In;
  template <class W> struct S {
    template <class U> requires Same<U, int> friend struct In;
  private:
    int secret = 13;
  };
  template <class U> requires Same<U, T> struct In {
    template <class W> static int read(const S<W>& s) { return s.secret; }
  };
};
O<int>::S<int> a;
int check() { return O<int>::In<int>::read(a); }
