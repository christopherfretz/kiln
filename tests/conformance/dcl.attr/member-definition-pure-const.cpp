// `pure` and `const` written only on the definition of a class template's
// member function, on an instantiation that returns `void`: ignored with
// clang's warning, as those of the declaration in the class (WP-4505).
//@ expect: compile-ok
//@ strict-diags
//@ diag: 12:11 warning "ignoring return value of function declared with pure attribute"
//@ diag: 12:28 warning "ignoring return value of function declared with pure attribute"
//@ diag: 13:40 warning "'const' attribute on function returning 'void'; attribute ignored"
//@ diag: 15:12 note "in instantiation of template class 'Q<void>' requested here"
template <class T> struct K { static T f(T); };
template <class T> __attribute__((pure)) T K<T>::f(T) { return T(); }
int u() { K<void *>::f(0); K<int>::f(1); return 0; }
template <class T> struct Q { static T f(int); };
template <class T> __attribute__((const)) T Q<T>::f(int) { return T(); }
void v() { Q<void>::f(0); }
