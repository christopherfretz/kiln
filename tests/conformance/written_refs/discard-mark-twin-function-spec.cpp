// Memo twin through a function template specialization (spec/ast.md
// §18.14.14): the trial of `h<Str>` substitutes its signature (the alias
// `ret_t<Str>`) and is discarded by its second argument; the later viable
// call hits the specialization memo. Both orders (`Str`: trial first,
// `Meta`: viable call first). Nothing of the signature is marked. The
// non-template candidates take `long`, so clang 22 does not defer the template.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-twin-function-spec.refs
#include "Inputs/discard_mark.h"
using namespace dm;
template <class T> struct Ret { using type = int; };
template <class T> using ret_t = typename Ret<T>::type;
template <class T> ret_t<T> h(T, Meta) { return 0; }
int h(Str, long) { return 1; }
int h(Meta, long) { return 1; }
int a = h(Str("a"), 1);
int b = h(Str("a"), Meta{});
int c = h(Meta{}, Meta{});
int d = h(Meta{}, 1);
