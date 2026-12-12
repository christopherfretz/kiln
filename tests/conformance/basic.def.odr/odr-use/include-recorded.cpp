// WP-5141 carry (spec/ast.md §29.6.11): pch-recorded.cpp with the
// header included as text; both check one golden, so the precompiled
// header's records answer as the text does. The directives and the
// declarations sit on the same lines as there.
//
//@ odr-uses: pch-recorded.odr
//@ std: c++20
//
#include "pch-recorded.h"
struct R { void run(); void idle(); };
void main_named();
void main_unused();
void main_user() {
  main_named();
  prefix_user();
  prefix_call(R{});
}
