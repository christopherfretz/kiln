// token-less-pch.cpp's prefix included as text (spec/ast.md §18.15.5,
// WP-3957): the same golden (the two files keep their code on the same
// lines).
//@ written-refs: token-less-pch.refs
//@ args: -fkiln-written-refs
//@ std: c++20
#include "Inputs/token_less_pch.h"
//
//
//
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
