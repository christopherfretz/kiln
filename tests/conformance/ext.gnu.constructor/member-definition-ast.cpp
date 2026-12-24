// The AST dump names `constructor` and `destructor` and prints the priority,
// 65535 when none is written (clang's `ConstructorAttr`, `DestructorAttr`), so
// it shows which declaration's attribute an instantiated member has: the
// definition's wins over the one in the class (WP-4505). clang prints an
// inherited attribute on the redeclaration too (`in_class`), kiln does not.
//@ expect: ast
//@ args: --target=x86_64-unknown-linux-gnu
//@ skip(clang): the clang-ast normalizer does not map declaration attributes yet (checked by hand against clang 19 and 22 `-ast-dump`)
template <class T> struct K {
  static void on_definition();
  __attribute__((constructor(300))) static void both();
  __attribute__((destructor)) static void in_class();
};
template <class T> __attribute__((constructor(200))) void K<T>::on_definition() {}
template <class T> __attribute__((constructor(250))) void K<T>::both() {}
template <class T> void K<T>::in_class() {}
template struct K<int>;
__attribute__((constructor)) void plain() {}
[[gnu::destructor(101)]] void scoped() {}
