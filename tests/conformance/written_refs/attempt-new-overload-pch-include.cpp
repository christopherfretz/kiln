// attempt-new-overload-pch.cpp's prefix included as text (WP-4997,
// spec/ast.md §18.14.12): the same golden (the two files keep their code on
// the same lines).
//
//
//
//
//@ written-refs: attempt-new-overload-pch.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++17
#include "Inputs/attempt_new_overload_pch.h"
namespace n { int g(const K &, int); }
bool a2 = probe<n::K>(0);
