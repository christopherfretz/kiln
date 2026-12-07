// [expr.prim.id.dtor], [class.member.lookup]: late unqualified destructor-name
// lookup through bases diagnoses ambiguity when bases name different types,
// and succeeds when bases name the same type.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 19:38 error "member 'Q' found in multiple base classes of different types"
//@ diag: 21:15 note "in instantiation of function template specialization 'f<AmbBases>' requested here"
//@ diag: 10:25 note "member type 'char' found by ambiguous name lookup"
//@ diag: 11:25 note "member type 'int' found by ambiguous name lookup"
struct AmbBase1 { using Q = char; };
struct AmbBase2 { using Q = int; };
struct AmbBases : AmbBase1, AmbBase2 {};

struct SameBases;
struct SameBase1 { using Q = SameBases; };
struct SameBase2 { using Q = SameBases; };
struct SameBases : SameBase1, SameBase2 {};

template<class T> void f(T* p) { p->~Q(); }

template void f<AmbBases>(AmbBases*);
template void f<SameBases>(SameBases*);
