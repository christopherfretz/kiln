// Clang checks the written storage class before matching a specialization (WP-3987).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 12:12 warning "explicit specialization cannot have a storage class"
//@ diag: 12:24 error "no function template matches function template specialization 'f'"
//@ diag: 11:24 note "candidate template ignored: failed template argument deduction"
//@ diag: 13:12 warning "explicit specialization cannot have a storage class"
//@ diag: 13:24 error "no function template matches function template specialization 'missing'"
//@ diag: 15:14 warning "explicit specialization cannot have a storage class"
//@ diag: 15:26 error "no candidate function template was found for dependent member function template specialization"
template<class T> void f(T);
template<> static void f(int, int);
template<> static void missing(int);
template<class T> struct A {
  template<> static void missing(int);
};
