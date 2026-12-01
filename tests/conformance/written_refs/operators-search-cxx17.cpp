// Operator name searches before C++20 (spec/ast.md §18.13.10): there are
// no rewritten or reversed candidates ([over.match.oper]/3.4 is C++20's,
// [diff.cpp17.over]/1), so `!=`, `==` and `<` search their own name only,
// and no reversed member search runs.
//@ args: -std=c++17
//@ written-refs: operators-search-cxx17.refs
namespace lib {
struct P {
  int v;
  constexpr bool operator<(const P &o) const { return v < o.v; }
};
constexpr bool operator==(const P &a, const P &b) { return a.v == b.v; }
constexpr bool operator!=(const P &a, const P &b) { return a.v != b.v; }
} // namespace lib
constexpr bool ne = lib::P{1} != lib::P{2};
static_assert(ne);
constexpr bool eq = lib::P{1} == lib::P{2};
static_assert(!eq);
constexpr bool lt = lib::P{1} < lib::P{2};
static_assert(lt);
