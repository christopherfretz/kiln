// PCH twin of macro-body-stringized-call-template.cpp: precompiled header
// carries the macros and declarations; consumer dump is identical (WP-5512).
//
//@ pch: Inputs/macro_body_stringized_call.h
//@ written-refs: macro-body-stringized-call-template.refs
//@ args: --target=aarch64-unknown-linux-gnu -fkiln-written-refs
//@ std: c++20
//
template<class T> int use(T x) { return OUTER(x, 1); }
template int use<int>(int);
