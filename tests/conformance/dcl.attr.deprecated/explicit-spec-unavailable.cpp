// [dcl.attr.deprecated]/4, [temp.expl.spec] (WP-4866): `__attribute__((unavailable))`
// in an out-of-line explicit specialization follows the same delayed-availability
// rule as `[[deprecated]]`: the decl-specifier return type still diagnoses, while
// the declarator parameter is discarded.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 14:30 error "'Unav' is unavailable: u"
//@ diag: 13:42 note "'Unav' has been explicitly marked unavailable here"
//@ diag: 14:38 error "'Unav' is unavailable: u"
//@ diag: 13:42 note "'Unav' has been explicitly marked unavailable here"
//@ diag: 15:12 error "'Unav' is unavailable: u"
//@ diag: 13:42 note "'Unav' has been explicitly marked unavailable here"
struct __attribute__((unavailable("u"))) Unav {};
template<class T> struct X { Unav* f(Unav*); };
template<> Unav* X<int>::f(Unav*) { return nullptr; }
