// WP-5141 carry (spec/ast.md §29.6.11): the precompiled header carries
// its odr-use records, so the consumer answers as include-recorded.cpp,
// which includes the header as text, against the same golden: an entity
// of the main file is used or not-used, and the use by an instantiation
// of the prefix's template is held by the specialization.
//@ pch: pch-recorded.h
//@ odr-uses: pch-recorded.odr
//@ std: c++20
// (the prefix comes from the precompiled header)
struct R { void run(); void idle(); };
void main_named();
void main_unused();
void main_user() {
  main_named();
  prefix_user();
  prefix_call(R{});
}
