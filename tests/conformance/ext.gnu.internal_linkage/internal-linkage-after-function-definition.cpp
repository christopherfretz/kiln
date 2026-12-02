// clang `internal_linkage` added by a redeclaration of a function after
// its definition: clang's `MergeFunctionDecl` checks the attribute before
// it merges the attributes, so it is "'internal_linkage' attribute does
// not appear on the first declaration" at the redeclaration's name,
// noting the previous declaration, as before a definition (function
// templates too). A variable's is merged first: after its definition it
// is ignored with "attribute declaration must precede definition"
// (`MergeVarDecl`). The accepted side: internal-linkage-first-declaration-ok.cpp.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 24:39 error "'internal_linkage' attribute does not appear on the first declaration"
//@ diag: 23:5 note "previous declaration is here"
//@ diag: 26:5 error "'internal_linkage' attribute does not appear on the first declaration"
//@ diag: 25:5 note "previous declaration is here"
//@ diag: 28:58 error "'internal_linkage' attribute does not appear on the first declaration"
//@ diag: 27:24 note "previous declaration is here"
//@ diag: 31:39 error "'internal_linkage' attribute does not appear on the first declaration"
//@ diag: 30:5 note "previous declaration is here"
//@ diag: 33:53 error "'internal_linkage' attribute does not appear on the first declaration"
//@ diag: 32:19 note "previous declaration is here"
//@ diag: 35:16 warning "attribute declaration must precede definition"
//@ diag: 34:5 note "previous definition is here"
int f() { return 1; }
__attribute__((internal_linkage)) int f();
int g() { return 2; }
int g() __attribute__((internal_linkage));
template <class T> int tf(T) { return 0; }
template <class T> __attribute__((internal_linkage)) int tf(T);
int h();
int h() { return 3; }
__attribute__((internal_linkage)) int h();
namespace N { int k() { return 4; } }
namespace N { __attribute__((internal_linkage)) int k(); }
int v = 1;
__attribute__((internal_linkage)) extern int v;
int u() { return f() + g() + h() + tf(0) + N::k() + v; }
