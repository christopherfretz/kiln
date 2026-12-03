// Header unit for ../internal-var-init-header-unit-run.cpp (WP-4143):
// matches clang 22 header-unit semantics: inline variables initialize once
// across importers via their shared guard, while internal-linkage variables
// (static, anonymous namespace, const) initialize once per directly
// importing translation unit.
#pragma once

inline int &hu_counter(int idx) {
  static int c[4] = {0, 0, 0, 0};
  return c[idx];
}

inline int hu_bump(int idx) { return ++hu_counter(idx); }

static int hu_s = hu_bump(0);
namespace {
int hu_a = hu_bump(1);
}
const int hu_c = hu_bump(2);
inline int hu_i = hu_bump(3);
