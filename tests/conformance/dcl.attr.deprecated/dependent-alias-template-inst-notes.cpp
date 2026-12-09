// [dcl.attr.deprecated]/4, [temp.alias], [temp.res.dep] (WP-4849):
// instantiation notes for dependent member alias templates inside function
// templates, class templates, function bodies, and member outer aliases
// (clang 19 diagnoses inside the alias's own instantiation frame).
//@ expect: compile-ok
//@ requires: clang<22
//@ strict-diags
//@ diag: 41:24 warning "'AT' is deprecated: at"
//@ diag: 41:24 note "in instantiation of template type alias 'AT' requested here"
//@ diag: 43:9 note "in instantiation of template class 'Wrap<S>' requested here"
//@ diag: 30:32 note "'AT' has been explicitly marked deprecated here"
//@ diag: 32:19 warning "'AT' is deprecated: at"
//@ diag: 32:19 note "in instantiation of template type alias 'AT' requested here"
//@ diag: 46:3 note "in instantiation of template type alias 'Aat' requested here"
//@ diag: 30:32 note "'AT' has been explicitly marked deprecated here"
//@ diag: 32:19 warning "'AT' is deprecated: at"
//@ diag: 32:19 note "in instantiation of template type alias 'AT' requested here"
//@ diag: 47:3 note "in instantiation of template type alias 'Aat' requested here"
//@ diag: 30:32 note "'AT' has been explicitly marked deprecated here"
//@ diag: 53:21 warning "'AT' is deprecated: at"
//@ diag: 53:21 note "in instantiation of template type alias 'AT' requested here"
//@ diag: 55:8 note "in instantiation of template type alias 'MemberAat' requested here"
//@ diag: 30:32 note "'AT' has been explicitly marked deprecated here"
//@ diag: 35:24 warning "'AT' is deprecated: at"
//@ diag: 35:24 note "in instantiation of template type alias 'AT' requested here"
//@ diag: 38:24 note "in instantiation of function template specialization 'fn_alias<S>' requested here"
//@ diag: 30:32 note "'AT' has been explicitly marked deprecated here"

struct S {
  template<class U> using AT [[deprecated("at")]] = U;
};
template<class T> using Aat = typename T::template AT<int>;

template<class T> void fn_alias() {
  typename T::template AT<int> x;
  (void)x;
}
void call_fn_alias() { fn_alias<S>(); }

template<class T> struct Wrap {
  typename T::template AT<int> m;
};
Wrap<S> w;

void use_in_fn() {
  Aat<S> a1;
  Aat<S> a2;
  (void)a1;
  (void)a2;
}

struct Outer {
  template<class T> using MemberAat = typename T::template AT<int>;
};
Outer::MemberAat<S> oa;
