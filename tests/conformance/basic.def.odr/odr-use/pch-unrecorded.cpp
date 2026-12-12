// WP-5133 carry (spec/ast.md §29.6.6): the precompiled header was made
// without odr-use records, so the consumer that records marks the prefix
// unrecorded. An entity of the main file with a record of this unit is
// used; one without a record is unknown(not-recorded), never not-used.
//@ pch: pch-unrecorded.h
//@ odr-uses: pch-unrecorded.odr
//@ std: c++20
void main_named();
void main_unused();
void main_user() {
  main_named();
  prefix_user();
}
