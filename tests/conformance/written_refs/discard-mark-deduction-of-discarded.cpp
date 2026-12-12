// Candidates tried while deducing a template that is itself discarded
// (spec/ast.md §18.14.14): `r`'s first default argument instantiates
// `Wrap<Str>`, whose member resolves `conv(Str)` and discards the `conv`
// template; `r`'s second default argument then fails, so `r` is discarded.
// The substitution frames are transparent and `Wrap<Str>` is completed
// only inside the trial, so every key, `conv`'s included, names `r`.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-deduction-of-discarded.refs
#include "Inputs/discard_mark.h"
using namespace dm;
template <class U, class = enable_if_t<is_convertible<U, Meta>::value>> int conv(U);
long conv(...);
template <class T> struct Wrap { using type = decltype(conv(declval<T>())); };
template <class T, class = typename Wrap<T>::type, class = typename T::nope> void r(T) {}
void r(...) {}
void use() { r(Str("x")); }
