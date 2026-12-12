// Skipped atoms (WP-5146): the dependent lookups of an atomic constraint
// the satisfaction check short-circuited need no account; the checked
// atoms (the deciding one and every one before it) keep theirs. A trait
// variable read through a template-id written in the checked atom is
// accounted by the key's own region (own-region trait reads).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: sat-skipped-atoms.refs

template <class T, class U> constexpr bool same_v = __is_same(T, U);
template <class T> constexpr bool loose_v = __is_layout_compatible(T, int);
template <class T, class U> constexpr bool part_v = __is_same(T, U);
template <class T> constexpr bool part_v<T, T *> = true;
struct S { static constexpr bool value = true; };
int probe(S);
constexpr bool far() { return same_v<int, long>; }

// Clean: the deciding atom is accounted; only skipped atoms look up.
template <class T> concept Clean = same_v<T, long> && T::value && (probe(T()) != 0);
// Disjunction: `T::value` is skipped by a true left operand, then the
// conjunction fails at an accounted atom.
template <class T> concept Or = (same_v<T, int> || T::value) && same_v<T, long>;
// Nested: a whole skipped subtree.
template <class T> concept Nested = same_v<T, long> && (T::value || probe(T()) != 0);
// Satisfied: the right operand of a true disjunction is skipped.
template <class T> concept Sat = same_v<T, int> || T::value;
// Flip: the deciding atom reads a value the account cannot prove.
template <class T> concept Flip = loose_v<T *> && T::value;
// Earlier: an earlier, true atom reads an unproved value.
template <class T> concept Earlier = loose_v<T> && same_v<T, long> && T::value;
// Partial: the deciding read selects among partial specializations.
template <class T> concept Partial = part_v<T, long> && T::value;
// Far: the deciding read is spelled in a function body, not in the atom.
template <class T> concept Far = far() && T::value;

// The type-constraint fails, so the requires-clause is skipped.
template <class T> concept Long = same_v<T, long>;
template <Long T> requires (T::value) int pick(T) { return 1; }
long pick(...) { return 0; }

static_assert(!Clean<int>);
static_assert(!Or<int>);
static_assert(!Nested<int>);
static_assert(Sat<int>);
static_assert(!Flip<int>);
static_assert(!Earlier<int>);
static_assert(!Partial<int>);
static_assert(!Far<int>);
static_assert(__is_same(decltype(pick(0)), long));
