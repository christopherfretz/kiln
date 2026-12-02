//@ expect: compile-fail
//@ strict-diags
//@ diag: 14:32 error "deleted definition must be first declaration"
//@ diag: 13:16 note "previous declaration is here"
// [dcl.fct.def.delete]/4. Only written declarations count toward the
// first declaration of an explicit specialization.
template<class T> int f(T);
template<> int f<int>(int) = delete;

template<class T> struct C { void q(); };
template<> void C<int>::q() = delete;

template<> int f<long>(long);
template<> int f<long>(long) = delete;
