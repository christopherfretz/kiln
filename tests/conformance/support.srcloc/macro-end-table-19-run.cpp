// [support.srcloc.cons], [cpp.replace.general], spec/ast.md §5.8
// "Position" (WP-5556): a source-location builtin inside a macro
// invocation, written there or in a default argument or default member
// initializer used there, has the position of the LAST token of the
// outermost invocation (clang `getExpansionRange(Loc).getEnd()`): the `)`
// of a function-like macro's, the name of an object-like macro. Each row
// is checked as a constant and at run time against
// Inputs/macro-end-expected.inc, which is what clang 19 and 22 print with
// -DPRINT_ROWS (V: clang 22's value, clang 19's).
// This is kiln at clang 19's level; macro-end-table-run.cpp runs at the
// oracle's.
//@ expect: run
//@ std: c++20
//@ args: -w '-DCMDID(...)=__VA_ARGS__' -fclang-compat=19
//@ skip(clang): kiln at a fixed level; macro-end-table-run.cpp runs clang
//@ stdout: 729 constants, 0 wrong
//@ stdout: 729 run-time values, 0 wrong
#include <cstdio>
#include <cstring>
#include <array>
#include <initializer_list>
#include "Inputs/macro-end-table.h"
#ifndef PRINT_ROWS
static const Row expected[] = {
#include "Inputs/macro-end-expected.inc"
};
constexpr unsigned count = sizeof(expected) / sizeof(expected[0]);
#endif
static unsigned at, wrong;
static const char *mode;
static void check(const char *name, P p) {
  const char *b = std::strrchr(p.f, '/');
  const char *f = b ? b + 1 : p.f;
#ifdef PRINT_ROWS
  std::printf("{\"%s\", %u, %u, \"%s\"},\n", name, p.l, p.c, f);
#else
  static const Row none = {"", 0, 0, ""};
  const Row &e = at < count ? expected[at] : none;
  if (std::strcmp(name, e.name) != 0 || p.l != e.l || p.c != e.c || std::strcmp(f, e.f) != 0) {
    ++wrong;
    std::printf("%s %s: %u:%u:%s, expected %s %u:%u:%s\n", mode, name, p.l, p.c, f, e.name, e.l, e.c, e.f);
  }
#endif
  ++at;
}
#define CE constexpr
namespace constant {
#include "Inputs/macro-end-rows.inc"
namespace forms {
#include "Inputs/macro-end-forms.inc"
}
}
#undef CE
#define CE
namespace runtime {
#include "Inputs/macro-end-rows.inc"
namespace forms {
#include "Inputs/macro-end-forms.inc"
}
}
int main() {
  mode = "constant";
  constant::run();
  constant::forms::run();
  std::printf("%u constants, %u wrong\n", at, wrong);
  at = wrong = 0;
  mode = "run time";
  runtime::run();
  runtime::forms::run();
  std::printf("%u run-time values, %u wrong\n", at, wrong);
}
