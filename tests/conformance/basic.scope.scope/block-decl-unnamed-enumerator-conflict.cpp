// [basic.link]/8.1 and /11.2, [basic.scope.scope]/4: a block-scope function
// or variable declaration whose name matches an enumerator of an unnamed
// enumeration in the enclosing namespace has the same target scope as that
// enumerator, so the two declarations conflict. clang 19 and 22 accept this
// (they reject it when the enumeration is named); GCC 14 and 16 reject it.
// Found in review of WP-3856.
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ xfail(clang): clang 19 and 22 accept a block declaration matching an unnamed enumeration's enumerator; GCC 14 and 16 reject it
//@ diag: 18:17 error "redefinition of 'red' as different kind of symbol"
//@ diag: 17:8 note "previous definition is here"
//@ diag: 20:23 error "redefinition of 'blue' as different kind of symbol"
//@ diag: 19:8 note "previous definition is here"
//@ diag: 21:47 error "redefinition of 'green' as different kind of symbol"
//@ diag: 21:22 note "previous definition is here"
enum { red };
void g() { void red(); }
enum { blue };
void h() { extern int blue; }
namespace N { enum { green }; void k() { void green(); } }
