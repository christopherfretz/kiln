// [dcl.fct.default]/4: the friend's default argument is written for the
// parameter after a function parameter pack. The earlier declaration's
// parameter is found by its place in the instantiated friend, where the
// pack has two elements, not by its place in the pattern.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 10:65 error "redefinition of default argument"
//@ diag: 12:15 note "in instantiation of template class 'F<char, char>' requested here"
//@ diag: 11:31 note "previous definition is here"
template <class... W> struct F { friend int pack(int, W..., int = 1) { return 1; } };
int pack(int, char, char, int = 5);
F<char, char> f;
