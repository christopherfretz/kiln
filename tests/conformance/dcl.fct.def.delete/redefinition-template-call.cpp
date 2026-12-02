// Calls recover differently from a rejected deletion in template contexts.
//@ std: c++26
//@ expect: compile-fail
//@ strict-diags
//@ diag: 17:24 error "redefinition of 't'"
//@ diag: 16:24 note "previous definition is here"
//@ diag: 18:14 error "no matching function for call to 't'"
//@ diag: 17:24 note "candidate template ignored: substitution failure [with U = int]"
//@ diag: 21:6 error "redefinition of 'tmpl'"
//@ diag: 20:6 note "previous definition is here"
//@ diag: 24:41 error "call to deleted function 'tmpl'"
//@ diag: 21:6 note "candidate function has been implicitly deleted"
//@ diag: 27:46 error "call to deleted function 'genuine'"
//@ diag: 28:15 note "in instantiation of function template specialization 'genuine_caller<int>' requested here"
//@ diag: 26:6 note "candidate function has been explicitly deleted"
template<class T> void t(T) {}
template<class U> void t(U) = delete;
void use() { t(1); }

void tmpl(int) {}
void tmpl(int) = delete;
template<class T> void caller(T t) { tmpl(t); }
template void caller<int>(int);
template<class T> void nondependent() { tmpl(1); }

void genuine(int) = delete;
template<class T> void genuine_caller(T t) { genuine(t); }
template void genuine_caller<int>(int);
