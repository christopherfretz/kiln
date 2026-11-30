// [temp.over.link]/6, [temp.friend]/1, [temp.constr.decl]: an unqualified
// friend class template naming an enclosing class template's member class
// template with an equivalent requires-clause is accepted at instantiation
// and grants friendship (WP-3782).
//@ expect: compile-ok

void f(long);
template <class T> struct O {
  template <class U> requires requires(U u) { f(u); } struct In;
  template <class W> struct S {
    template <class U> requires requires(U u) { f(u); } friend struct In;
  private:
    int secret = 7;
  };
  template <class U> requires requires(U u) { f(u); } struct In {
    template <class W> static int read(const S<W>& s) { return s.secret; }
  };
};
O<int>::S<char> inst;
int check() { return O<int>::In<int>::read(inst); }
