// attempt-pass-region-pch.cpp's prefix included as text (WP-5001,
// spec/ast.md §18.14.12): the same golden (the two files keep their code
// on the same lines).
//
//
//
//
//
//@ written-refs: attempt-pass-region-pch.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++17
#include "Inputs/attempt_pass_region_pch.h"
namespace c3 { struct K { using type = int; }; }
int x3 = f3<c3::K>(nullptr);
namespace t1 { struct K { using type = int; }; }
int xt = ft<t1::K>(0L);
namespace r1 { int g(K, unsigned); }
int xr2 = fr<r1::K>(0L);
