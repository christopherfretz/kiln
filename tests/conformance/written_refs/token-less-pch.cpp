// Token-less rows of a precompiled prefix (spec/ast.md §18.15.5, WP-3957)
// are carried in its snapshot with their holders, and so are the
// definition-context routes of its defaulted comparisons: the dump is the
// one a compile that includes the header gives (token-less-pch-include.cpp).
//
//
//@ pch: Inputs/token_less_pch.h
//@ written-refs: token-less-pch.refs
//@ args: -fkiln-written-refs
//@ std: c++20
struct H1 {
  tl::R r;
  tl::P p;
  tl::V v;
  bool operator==(const H1 &) const;
};
bool use(legacy::Eq a, direct::Eq b, legacy::Box<H1> c, legacy::Box<tl::V> d) {
  return a == a && b == b && c.sum() == 0 && d == d;
}
int twice(legacy::Box<H1> c) {
  auto [x, y] = tl::P{1, 2};
  return c.sum() + x + y;
}
