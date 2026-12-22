// Call spelled in an outer macro's body and stringized by an inner macro in a
// function template with an explicit instantiation (reduced from real code,
// WP-5512); shares its golden with macro-body-stringized-call-pch.cpp.
//@ written-refs: macro-body-stringized-call-template.refs
//@ args: --target=aarch64-unknown-linux-gnu -fkiln-written-refs
//@ std: c++20
#include "Inputs/macro_body_stringized_call.h"
//
template<class T> int use(T x) { return OUTER(x, 1); }
template int use<int>(int);
