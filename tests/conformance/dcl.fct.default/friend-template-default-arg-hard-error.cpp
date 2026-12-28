// The definition of a class is not in the immediate context of the
// substitution that completes it: a default
// argument that its friend adds to an earlier function template
// ([dcl.fct.default]/4) is an error, not a substitution failure.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ diag: 23:46 error "default arguments cannot be added to a function template that has already been declared"
//@ diag: 26:29 note "in instantiation of template class 'K<int>' requested here"
//@ diag: 29:16 note "while substituting deduced template arguments into function template 'pick' [with T = int]"
//@ diag: 21:24 note "previous template declaration is here"
//@ diag: 23:46 error "default arguments cannot be added to a function template that has already been declared"
//@ diag: 30:59 note "in instantiation of template class 'K<long>' requested here"
//@ diag: 30:50 note "in instantiation of requirement here"
//@ diag: 30:39 note "while substituting template arguments into constraint expression here"
//@ diag: 31:20 note "while checking the satisfaction of concept 'has_type<long>' requested here"
//@ diag: 21:24 note "previous template declaration is here"
//@ diag: 23:33 error "redefinition of 'probe'"
//@ diag: 23:33 note "previous definition is here"
template <class U> int probe(U, int);
template <class T> struct K {
  template <class U> friend int probe(U, int = 1) { return 1; }
  using type = int;
};
template <class T> typename K<T>::type pick(T *) { return 1; }
template <class T> char pick(...) { return 2; }
int *p;
int a = sizeof(pick(p));
template <class T> concept has_type = requires { typename K<T>::type; };
constexpr bool b = has_type<long>;
