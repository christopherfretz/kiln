// [dcl.fct.def.delete]/4: a deleted function shall be deleted on its first
// declaration. A specialization's friend `= delete` after a namespace-scope
// declaration of the same function redeclares it, so the program is
// ill-formed.
// Verified against clang 19 and clang 22.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 13:45 error "deleted definition must be first declaration"
//@ diag: 16:13 note "in instantiation of template class 'n::Del<int>' requested here"
//@ diag: 15:20 note "previous declaration is here"

namespace n {
template <class T> struct Del { friend void del_f(int) = delete; T x{}; };
}
namespace n { void del_f(int); }
n::Del<int> d;
