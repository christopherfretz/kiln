// `diagnose_if` and `nonnull` in the class and on the definition of a class
// template's member function: the instantiation has both, also when they are
// the same, and a note names the one in the class (clang
// `InheritEvenIfAlreadyPresent`; WP-4505).
//@ expect: compile-ok
//@ strict-diags
//@ args: -Wall
//@ diag: 29:12 warning "one"
//@ diag: 20:32 note "from 'diagnose_if' attribute on 'two':"
//@ diag: 29:12 warning "two"
//@ diag: 24:35 note "from 'diagnose_if' attribute on 'two':"
//@ diag: 30:12 warning "same"
//@ diag: 21:33 note "from 'diagnose_if' attribute on 'same':"
//@ diag: 30:12 warning "same"
//@ diag: 25:35 note "from 'diagnose_if' attribute on 'same':"
//@ diag: 26:74 warning "nonnull parameter 'p' will evaluate to 'true' on first encounter"
//@ diag: 31:12 note "in instantiation of member function 'K<int>::null' requested here"
//@ diag: 22:18 note "declared 'nonnull' here"
template <class T> struct K {
  void two(int) __attribute__((diagnose_if(true, "one", "warning")));
  void same(int) __attribute__((diagnose_if(true, "same", "warning")));
  __attribute__((nonnull)) void null(T*);
};
template <class T> __attribute__((diagnose_if(true, "two", "warning"))) void K<T>::two(int) {}
template <class T> __attribute__((diagnose_if(true, "same", "warning"))) void K<T>::same(int) {}
template <class T> __attribute__((nonnull)) void K<T>::null(T* p) { if (!p) return; }
int u;
void use() {
  K<int>().two(1);
  K<int>().same(1);
  K<int>().null(&u);
}
