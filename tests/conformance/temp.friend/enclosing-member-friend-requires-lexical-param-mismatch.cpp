// [temp.over.link]/6, [temp.friend]/1, [temp.constr.decl]: an unqualified
// friend class template targeting an enclosing class template's member class
// template whose requires-clause names the befriending class template's own
// parameter W (rather than the target's semantic-context parameter T or a
// matching concrete type) is rejected even when T and W both instantiate to
// int (WP-3782).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 17:33 error "requires clause differs in template redeclaration"
//@ diag: 20:16 note "in instantiation of template class 'O<int>::S<int>' requested here"
//@ diag: 15:31 note "previous template declaration is here"

template <class T, class U> concept Same = __is_same(T, U);
template <class T> struct O {
  template <class U> requires Same<U, T> struct In;
  template <class W> struct S {
    template <class U> requires Same<U, W> friend struct In;
  };
};
O<int>::S<int> a;
