// clang `internal_linkage` on a variable template partial specialization
// (WP-3942; clang's subject `Var` is exactly a `VarDecl`, which a
// `VarTemplatePartialSpecializationDecl` is not): a warning, and the
// attribute is dropped, so `ilv<int *>` keeps the primary's (external)
// linkage and mangling (`_Z3ilvIPiE`, `linkonce_odr`; clang 19 and 22).
// On the primary template it applies (`_ZL3ilwIiE`, internal) and a
// partial specialization of that template is still instantiated.
//@ expect: run
//@ strict-diags
//@ diag: 15:35 warning "'internal_linkage' attribute only applies to variables, functions and classes"
//@ diag: 17:48 warning "'internal_linkage' attribute only applies to variables, functions and classes"
//@ stdout: 1 2 3 4 5
extern "C" int printf(const char *, ...);
template <class T> int ilv = 1;
template <class T> __attribute__((internal_linkage)) int ilv<T *> = 2;
template <class T> int ilx = 0;
template <class T> int ilx<T &> __attribute__((internal_linkage)) = 3;
template <class T> __attribute__((internal_linkage)) int ilw = 4;
template <class T> int ilw<T *> = 5;
int main() { printf("%d %d %d %d %d\n", ilv<int>, ilv<int *>, ilx<int &>, ilw<int>, ilw<int *>); }
