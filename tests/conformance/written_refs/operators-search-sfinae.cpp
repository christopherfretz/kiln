// A dependent operator whose instantiation fails or is substituted out
// leaves no per-specialization row (spec/ast.md §18.13.10), so the
// dependent entry's record marks the member, reversed-member and
// argument-dependent searches (and, for `operator==`, the
// [over.match.oper]/4 `operator!=` searches) as run per instantiation
// ([temp.dep.candidate]/1): declaring `bool operator==(D, D)` in `M` would
// make `Eq<M::D>` true ([over.match.oper]/3.4.3, [temp.constr.atomic]) and
// `eq(M::D{}, M::D{})` select the template ([temp.deduct.general]/8),
// though no row of either names `M`.
//@ written-refs: operators-search-sfinae.refs
namespace M {
struct D {};
} // namespace M
template <class T> concept Eq = requires(T a) { a != a; };
static_assert(!Eq<M::D>);
template <class T> auto eq(T a, T b) -> decltype(a == b) { return a == b; }
int eq(...);
static_assert(sizeof(eq(M::D{}, M::D{})) == sizeof(int));
