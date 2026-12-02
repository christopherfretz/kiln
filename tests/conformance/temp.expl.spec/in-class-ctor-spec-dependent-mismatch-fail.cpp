// [temp.expl.spec]/2, [temp.deduct.decl] (WP-3861): a class-scope
// specialization `Q(T)` of `template <class U> explicit Q(U *)` that the
// pattern cannot match yet is matched in each instantiation; in `Q<int>`
// no specialization of the template has the type `Q(int)`.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 14:15 error "no function template matches function template specialization 'Q'"
//@ diag: 17:8 note "in instantiation of template class 'Q<int>' requested here"
//@ diag: 13:31 note "candidate template ignored: could not match 'U *' against 'int'"
template <class T> struct Q {
  int v;
  template <class U> explicit Q(U *) : v(1) {}
  template <> Q(T) : v(2) {}
};
Q<int *> ok((int *)0);
Q<int> bad((int *)0);
