// Operator name searches of a dependent operator (spec/ast.md §18.13.10):
// the entry records the names unqualified lookup searched at the template
// definition ([temp.dep.candidate]/1, [over.match.oper]/3.2), `operator!=`
// and `operator==` for a `!=` (/3.4.3), with what it found as the entry's
// found set; each specialization's row records every search of its
// resolution: `ne<legacy::P>` rewrites `!=` to `legacy::operator==` found
// by ADL, `ne<mem::Q>` selects the member `mem::Q::operator!=`.
//@ written-refs: operators-search-dependent.refs
namespace legacy {
struct P {
  int v;
};
constexpr bool operator==(const P &a, const P &b) { return a.v == b.v; }
} // namespace legacy
namespace mem {
struct Q {
  int v;
  constexpr bool operator!=(const Q &o) const { return v != o.v; }
};
} // namespace mem
struct G {};
constexpr bool operator==(G, G) { return true; }

template <class T> constexpr bool ne(const T &a, const T &b) { return a != b; }
static_assert(!ne(legacy::P{1}, legacy::P{1}));
static_assert(!ne(mem::Q{1}, mem::Q{1}));
