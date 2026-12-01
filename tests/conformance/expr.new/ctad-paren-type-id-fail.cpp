// [expr.new]/2, [dcl.type.class.deduct]/2 (WP-3917): parenthesised CTAD
// new-type-id diagnostics for failed deduction (non-template and template
// instantiation) and invalid compound type `new (H2 *)`. Found by a tooling
// client.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 29:18 error "no viable constructor or deduction guide for deduction of template arguments of 'OnlyPtr'"
//@ diag: 20:27 note "candidate template ignored: could not match 'OnlyPtr<T>' against 'int'"
//@ diag: 20:27 note "implicit deduction guide declared as 'template <class T> OnlyPtr(OnlyPtr<T>) -> OnlyPtr<T>'"
//@ diag: 21:3 note "candidate template ignored: could not match 'T *' against 'int'"
//@ diag: 21:3 note "implicit deduction guide declared as 'template <class T> OnlyPtr(T *) -> OnlyPtr<T>'"
//@ diag: 30:26 error "cannot form pointer to deduced class template specialization type"
//@ diag: 25:18 error "no viable constructor or deduction guide for deduction of template arguments of 'OnlyPtr'"
//@ diag: 31:3 note "in instantiation of function template specialization 'f<int>' requested here"
//@ diag: 20:27 note "candidate template ignored: could not match 'OnlyPtr<T>' against 'int'"
//@ diag: 20:27 note "implicit deduction guide declared as 'template <class T> OnlyPtr(OnlyPtr<T>) -> OnlyPtr<T>'"
//@ diag: 21:3 note "candidate template ignored: could not match 'T *' against 'int'"
//@ diag: 21:3 note "implicit deduction guide declared as 'template <class T> OnlyPtr(T *) -> OnlyPtr<T>'"
template <class T> struct OnlyPtr {
  OnlyPtr(T *);
};

template <class T> void f(T t) {
  auto *p = new (OnlyPtr)(t);
}

void g() {
  auto *a = new (OnlyPtr)(1);
  auto *b = new (OnlyPtr *)(nullptr);
  f(1);
}
