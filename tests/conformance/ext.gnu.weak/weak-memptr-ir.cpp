// GNU `weak` / clang `weak_import` pointer-to-member-function null checks
// (WP-4376): weak member function pointers are not folded to true, so
// `if (&S::a) s.a();` keeps the runtime null branch and `bool b = &S::a !=
// nullptr;` emits dynamic initialization against the `extern_weak` symbol.
//@ expect: ir
//@ std: c++20
#include "Inputs/weak-memptr.h"
