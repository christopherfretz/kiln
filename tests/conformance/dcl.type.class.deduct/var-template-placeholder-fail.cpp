// [dcl.type.class.deduct]/1, [temp.inst]/7 (WP-3912): failed CTAD when
// instantiating a variable template whose declared type is a class-template
// placeholder (or template template parameter placeholder). Found by a tooling
// client.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 24:35 error "no viable constructor or deduction guide for deduction of template arguments of 'OnlyPtr'"
//@ diag: 27:10 note "in instantiation of variable template specialization 'vp' requested here"
//@ diag: 20:27 note "candidate template ignored: could not match 'OnlyPtr<T>' against 'int'"
//@ diag: 20:27 note "implicit deduction guide declared as 'template <class T> OnlyPtr(OnlyPtr<T>) -> OnlyPtr<T>'"
//@ diag: 21:3 note "candidate template ignored: could not match 'T *' against 'int'"
//@ diag: 21:3 note "implicit deduction guide declared as 'template <class T> OnlyPtr(T *) -> OnlyPtr<T>'"
//@ diag: 25:48 error "no viable constructor or deduction guide for deduction of template arguments of 'OnlyPtr'"
//@ diag: 28:10 note "in instantiation of variable template specialization 'vt' requested here"
//@ diag: 20:27 note "candidate template ignored: could not match 'OnlyPtr<T>' against 'int'"
//@ diag: 20:27 note "implicit deduction guide declared as 'template <class T> OnlyPtr(OnlyPtr<T>) -> OnlyPtr<T>'"
//@ diag: 21:3 note "candidate template ignored: could not match 'T *' against 'int'"
//@ diag: 21:3 note "implicit deduction guide declared as 'template <class T> OnlyPtr(T *) -> OnlyPtr<T>'"
template <class T> struct OnlyPtr {
  OnlyPtr(T *);
};

template <class T> inline OnlyPtr vp(T{});
template <template <class> class TT> inline TT vt(1);

auto a = vp<int>;
auto b = vt<OnlyPtr>;
