// inst-member-template-head-pch.cpp's prefix included as text
// (spec/ast.md §18.9.4): the same golden (the two files keep their code
// on the same lines).
//
//
//
//
//
//@ written-refs: inst-member-template-head-pch.refs
//@ args: -fkiln-written-refs
//@ std: c++20
#include "Inputs/member_head_pch.h"
int run() { return mh::M<int>::g(mh::B{}) + mh::M<int>::I<mh::B>{}.u.m + mh::M<int>::v<mh::B> + mh::pf<mh::B>() + mh::M<int>::J<mh::B>{}.z.m + mh::TA<mh::B>{}.m + mh::CC<mh::B> + mh::lf<mh::B>(); }
