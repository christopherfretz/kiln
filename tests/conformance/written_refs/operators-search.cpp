// Operator name searches (spec/ast.md §18.13.10): every `operator` row lists
// each operator name overload resolution searched for the expression
// ([over.match.oper]/3) and, per name, which searches ran: member
// candidates in the class of the first operand (/3.1, `member`), in the
// class of the second for the reversed candidates (/3.4.2, /3.4.4 apply
// /3.1 to `y @ x`, `member-rev`), unqualified non-member lookup (/3.2,
// `unqualified`) and argument-dependent lookup (/3.2, [basic.lookup.argdep],
// `adl`) with the declarations it found. Since C++20:
// - `x != y` searches `operator!=` and `operator==` (/3.4.3; the reversed
//   `==` candidates, /3.4.4, search `y`'s class);
// - `x == y` searches `operator==` (and `y`'s class for the reversed ones);
// - `x < y` (`>`, `<=`, `>=`) searches the operator and `operator<=>`
//   (/3.4.1, /3.4.2);
// - `x <=> y` searches `operator<=>` (and `y`'s class, /3.4.2);
// - every other operator searches its own name; `=`, `[]`, `()` and `->`
//   their members only ([over.ass]/1, [over.sub]/1, [over.call]/1,
//   [over.ref]/1).
// Member searches run only for a complete class operand (/3.1): an
// enumeration has none.
//@ written-refs: operators-search.refs
namespace acme {
template <class T> constexpr bool operator!=(T &&, T &&) { return true; }
} // namespace acme
namespace legacy {
struct P {
  int v;
};
constexpr bool operator==(const P &a, const P &b) { return a.v == b.v; }
} // namespace legacy

// Reduced from downstream code: `!=` is rewritten to `legacy::operator==`.
// Moving `legacy`'s declarations into `acme` makes ADL find
// `acme::operator!=`, which then wins (a non-rewritten candidate), so the
// row must say that `operator!=` was searched by ADL too.
constexpr bool k() { return legacy::P{1} != legacy::P{1}; }
static_assert(!k());

namespace ord {
struct O {
  int v;
  constexpr int operator<=>(const O &o) const { return v - o.v; }
  constexpr O operator+(const O &o) const { return {v + o.v}; }
  constexpr int operator[](int i) const { return v + i; }
};
} // namespace ord

// `<` through the member `operator<=>` (a rewritten candidate); `<=>`
// itself; a member `+`; a member-only `[]` and `=`.
constexpr bool lt = ord::O{1} < ord::O{2};
static_assert(lt);
constexpr int cmp = ord::O{3} <=> ord::O{1};
static_assert(cmp == 2);
constexpr int sum = (ord::O{1} + ord::O{2}).v;
static_assert(sum == 3);
constexpr int sub = ord::O{4}[1];
static_assert(sub == 5);
constexpr int assign() {
  ord::O a{1}, b{2};
  a = b;
  return a.v;
}
static_assert(assign() == 2);

// A reversed candidate: `x == y` selects `operator==(const Y &, const X &)`
// with its operands swapped (/3.4.4); `y`'s class is searched for the
// reversed member candidates.
namespace rev {
struct X {
  int v;
};
struct Y {
  int v;
};
constexpr bool operator==(const Y &y, const X &x) { return y.v == x.v; }
} // namespace rev
constexpr bool r1 = rev::X{1} == rev::Y{1};
static_assert(r1);

// A built-in candidate on enumeration operands: no member search, the
// non-member searches of `<` and `<=>` still ran.
namespace en {
enum E { a, b };
} // namespace en
constexpr bool e1 = en::a < en::b;
static_assert(e1);
