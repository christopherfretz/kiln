//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): clang and GCC reject it
// [basic.scope.scope]/4: beside a function template of the namespace, a
// block-scope declaration in it redeclares the variable of the inline namespace,
// which no block there declared first; the conflict is not diagnosed. WP-6270.
namespace a {
inline namespace i { extern "C" int x; }
template <class T> void x();
void g() { extern int x; }
}
