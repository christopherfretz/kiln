// The program of inst-dependent-value-pack-noexcept-type.cpp at clang compat
// 22. A type trait over a pack is not evaluated in a pattern there and the
// function is not chosen again for the elements (WP-6028): the type of the
// parameter stays unresolved and kiln crashes at the call.
//@ expect: run
//@ requires: clang>=22
//@ std: c++20
//@ xfail(kiln): WP-6028, UnresolvedLookupExpr in codegen
//@ stdout: 16
#include "inst-dependent-value-pack-noexcept-type.cpp"
