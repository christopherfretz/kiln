// [temp.over.link]/6, [temp.friend]/1, [temp.constr.decl]: an unqualified
// friend class template naming an enclosing class template's member class
// template whose requires-clause resolves unqualified lookup differently from
// the member template's declaration is rejected at instantiation with
// "requires clause differs in template redeclaration" (WP-3782).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 17:33 error "requires clause differs in template redeclaration"
//@ diag: 20:17 note "in instantiation of template class 'O<int>::S<char>' requested here"
//@ diag: 14:31 note "previous template declaration is here"

void f(long);
template <class T> struct O {
  template <class U> requires requires(U u) { f(u); } struct In;
  static void f(int);
  template <class W> struct S {
    template <class U> requires requires(U u) { f(u); } friend struct In;
  };
};
O<int>::S<char> inst;
