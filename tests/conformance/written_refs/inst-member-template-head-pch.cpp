// Member template heads, alias template, concept and generic lambda
// heads and placeholder constraints (spec/ast.md §18.9.4, §18.10.1,
// WP-3919, WP-3920): the prefix instantiates `M<int>`, so the rebuilt
// types of its member templates' heads, their written locations and
// pattern nodes come from the snapshot; the main file's specializations
// for `mh::B` resolve them, as they do `TA`, `CC` and `lf`'s lambda's
// defaults, also used in the prefix for `mh::A`. The dump is the one a compile
// that includes the header gives (inst-member-template-head-pch-include.cpp).
//@ pch: Inputs/member_head_pch.h
//@ written-refs: inst-member-template-head-pch.refs
//@ args: -fkiln-written-refs
//@ std: c++20
int run() { return mh::M<int>::g(mh::B{}) + mh::M<int>::I<mh::B>{}.u.m + mh::M<int>::v<mh::B> + mh::pf<mh::B>() + mh::M<int>::J<mh::B>{}.z.m + mh::TA<mh::B>{}.m + mh::CC<mh::B> + mh::lf<mh::B>(); }
