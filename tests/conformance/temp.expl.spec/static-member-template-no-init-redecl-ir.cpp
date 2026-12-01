// [temp.expl.spec]/14, [dcl.inline]: a non-defining explicit specialization
// declaration followed by an `inline` defining specialization merges `inline`
// onto the specialization, emitting `linkonce_odr` with a comdat matching clang
// (WP-3892).
//@ std: c++20
//@ expect: ir
//@ min-oracle: 22
struct S { template <class T> static inline int m = 1; };
template <> int S::m<int>;
template <> inline int S::m<int> = 9;
int r = S::m<int>;
