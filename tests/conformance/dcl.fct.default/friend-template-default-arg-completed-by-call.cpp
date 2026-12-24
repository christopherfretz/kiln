// Reduced from real code. The class template's specialization is completed
// by overload resolution, for the conversion of an argument to
// `const K<int> &`; the friend's default argument is an error then too
// ([dcl.fct.default]/4), and the note names the argument.
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ diag: 12:74 error "default arguments cannot be added to a function template that has already been declared"
//@ diag: 18:32 note "in instantiation of template class 'K<int>' requested here"
//@ diag: 11:24 note "previous template declaration is here"
template <class U> int probe(U, int);
template <class T> struct K { template <class U> friend int probe(U, int = 1) { return 1; } };
int touch(...);
namespace acme {
int touch(const K<int> &);
struct E { int v; };
}
constexpr int x = sizeof(touch(acme::E{}));
