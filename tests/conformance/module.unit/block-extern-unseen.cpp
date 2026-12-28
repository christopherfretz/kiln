// [basic.link]/10: a friend does not conflict with a block-scope declaration in
// a unit that its own does not see: a partition that its module does not
// export; nor, in a module, with one of the global module in another unit, also
// for a friend of a third module's class template, unless that declaration is
// exported. WP-5751.
//@ expect: compile-fail
//@ std: c++20
//@ module: be_u:p=Inputs/block-extern-unseen-part.cppm
//@ module: be_u=Inputs/block-extern-unseen.cppm
//@ module: be_uf=Inputs/block-extern-unseen-fragment.cppm
//@ module: be_ut=Inputs/block-extern-unseen-through.cppm
//@ strict-diags
//@ diag: 19:23 error "functions that differ only in their return type cannot be overloaded"
export module be_un;
import be_u;
import be_ut;
struct S { friend int h(int); friend int th(int); friend int g(int); };
Friend<int> friend_of;
struct E { friend int e(int); };
