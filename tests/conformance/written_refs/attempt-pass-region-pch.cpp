// A `Deduce`-step failure and pass split by a PCH prefix (WP-5001,
// spec/ast.md §18.14.12): `f3<c3::K>`'s address fails in a parameter type
// in the prefix and a call passes after it (diverged); `ft<t1::K>`'s
// address fails in the trailing return type in the prefix and only a call
// follows (not diverged); `fr<r1::K>`'s call passes in the prefix and a
// call fails in a parameter type after an overload makes it ambiguous
// (diverged). attempt-pass-region-pch-include.cpp includes the prefix as
// text and has the same golden.
//@ pch: Inputs/attempt_pass_region_pch.h
//@ written-refs: attempt-pass-region-pch.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++17
namespace c3 { struct K { using type = int; }; }
int x3 = f3<c3::K>(nullptr);
namespace t1 { struct K { using type = int; }; }
int xt = ft<t1::K>(0L);
namespace r1 { int g(K, unsigned); }
int xr2 = fr<r1::K>(0L);
