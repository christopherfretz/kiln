// [dcl.fct.def.delete]/2, [basic.link]/6: a block-scope redeclaration
// of a deleted function is usable as a declaration only. A dependent
// declaration is matched to its namespace entity at instantiation.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 27:28 error "attempt to use a deleted function"
//@ diag: 27:16 note "'plain' has been explicitly marked deleted here"
//@ diag: 29:68 error "attempt to use a deleted function"
//@ diag: 29:56 note "'fixed' has been explicitly marked deleted here"
//@ diag: 41:38 error "attempt to use a deleted function"
//@ diag: 39:14 note "'member' has been explicitly marked deleted here"
//@ diag: 48:74 error "attempt to use a deleted function"
//@ diag: 48:62 note "'known' has been explicitly marked deleted here"
//@ diag: 51:60 error "call to deleted function 'overload'"
//@ diag: 51:25 note "candidate function has been implicitly deleted"
//@ diag: 51:44 note "candidate function"
//@ diag: 32:52 error "attempt to use a deleted function"
//@ diag: 34:11 note "in instantiation of function template specialization 'f<int>' requested here"
//@ diag: 32:37 note "'dep' has been explicitly marked deleted here"
//@ diag: 35:64 error "attempt to use a deleted function"
//@ diag: 37:12 note "in instantiation of function template specialization 'late<int>' requested here"
//@ diag: 35:47 note "'after' has been explicitly marked deleted here"
//@ diag: 45:58 error "attempt to use a deleted function"
//@ diag: 46:22 note "in instantiation of function template specialization 'address<int>' requested here"
//@ diag: 45:40 note "'ref' has been explicitly marked deleted here"
int plain(int) = delete;
void p() { int plain(int); plain(0); }
int fixed(int) = delete;
template <class T> void uninstantiated(T) { extern int fixed(int); fixed(0); }
int dep(int) = delete;
int dep(long) { return 1; }
template <class T> int f(T v) { int dep(T); return dep(v); }
int ok = f(0L);
int bad = f(0);
template <class T> int late(T v) { extern int after(T); return after(v); }
int after(int) = delete;
int bad2 = late(0);
struct C {
  static int member(int) = delete;
  template<class T> void f(T v) { int member(T); member(v); }
  template<class T> void g(T v) { C::member(v); }
};
void use(C c) { c.f(0); c.g(0); }
int ref(int) = delete;
template<class T> void address() { int ref(T); auto p = &ref; }
void use_address() { address<int>(); }
int known(int) = delete;
template<class T> void known_before_instantiation(T v) { int known(int); known(v); }
int overload(int) = delete;
int overload(long);
void overloaded() { int overload(int); int overload(long); overload(0); }
template<class T> void declaration_only() { int dep(T); }
template void declaration_only<int>();
