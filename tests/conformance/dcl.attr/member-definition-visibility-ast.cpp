// `visibility` on the definition of a class template's member: not on the
// instantiated member, whether a function or a static data member (clang
// does not clone the attribute). The only `VisibilityAttr`s are the two
// written (WP-4505). What codegen reads for the visibility is another rule
// (spec/codegen.md "Symbol visibility"; WP-4002).
//@ expect: ast
//@ args: --target=x86_64-unknown-linux-gnu
//@ skip(clang): the clang-ast normalizer does not map declaration attributes yet (checked by hand against clang 19 and 22 `-ast-dump`)
template <class T> struct K { static void f(); static int d; };
template <class T> __attribute__((visibility("hidden"))) void K<T>::f() {}
template <class T> __attribute__((visibility("hidden"))) int K<T>::d = 1;
int u() { K<char>::f(); return K<char>::d; }
