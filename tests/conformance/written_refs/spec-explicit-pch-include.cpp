// spec-explicit-pch.cpp's prefix included as text (spec/ast.md
// §18.9.4): the same golden (the two files keep their code on the same
// lines).
//
//
//
//
//
//@ written-refs: spec-explicit-pch.refs
//@ args: -fkiln-written-refs
//@ std: c++20
#include "Inputs/spec_explicit_pch.h"
int run() { sx::f3<sx::S>({}, {}, {}); sx::e2<sx::S>({}, {}); return sx::m2(sx::S{}); }
