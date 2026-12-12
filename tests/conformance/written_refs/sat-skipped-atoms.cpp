// Skipped atoms (WP-5146): the dependent lookups of an atomic constraint
// the satisfaction check short-circuited need no account; the checked
// atoms (the deciding one and every one before it) keep theirs, for an
// unsatisfied conjunction and a satisfied disjunction alike. A read of a
// structural trait variable through a template-id written in the checked
// atom is accounted by the key's own region (own-region trait reads).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: sat-skipped-atoms.refs

template <class T, class U> constexpr bool same_v = __is_same(T, U);
template <class T> constexpr bool loose_v = __is_layout_compatible(T, int);
template <class T> constexpr bool dflt_v = __is_constructible(T);
template <class T, class U> constexpr bool part_v = __is_same(T, U);
template <class T> constexpr bool part_v<T, T *> = true;
struct S { static constexpr bool value = true; };
int probe(S);
constexpr bool far() { return same_v<int, long>; }

// A class whose default constructibility rests on an unkeyed `noexcept`:
// `DT<int>` is default constructible, `DT<long>` is not.
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B> struct Dt {};
template <> struct Dt<false> { Dt() = delete; };
template <class T> struct H { Dt<noexcept(W<T>())> d; };
template <class T> struct DT { H<T> h; };

// Unsatisfied conjunctions. Clean: the deciding atom is accounted and
// only skipped atoms look up.
template <class T> concept Clean = same_v<T, long> && T::value && (probe(T()) != 0);
// A satisfied disjunction inside, then a failing accounted atom.
template <class T> concept Or = (same_v<T, int> || T::value) && same_v<T, long>;
// A whole skipped subtree.
template <class T> concept Nested = same_v<T, long> && (T::value || probe(T()) != 0);
// Flip: the deciding atom reads a value the account cannot prove.
template <class T> concept Flip = loose_v<T *> && T::value;
template <class T> concept FlipNested = loose_v<T *> && (T::value || probe(T()) != 0);
// Earlier: an earlier, true atom reads an unproved value.
template <class T> concept Earlier = loose_v<T> && same_v<T, long> && T::value;

// Satisfied disjunctions: the skipped right operand needs no account.
template <class T> concept Sat = same_v<T, int> || T::value;
template <class T> concept SatNested = same_v<T, int> || (T::value && probe(T()) != 0);
template <class T> concept SatFlip = loose_v<T> || T::value;
template <class T> concept SatFlipNested = loose_v<T> || (T::value && probe(T()) != 0);
// An earlier, false atom reads an unproved value.
template <class T> concept SatEarlier = (loose_v<T *> || same_v<T, int>) || T::value;

// Fold expressions: a fold is one atom whose substitution expands every
// element, so its entries are never exempt; a whole skipped fold is.
template <class... T> concept Fold = (same_v<T, long> && ...) && (T::value && ...);
template <class... T> concept FoldFlip = (loose_v<T *> && ...) && (T::value && ...);
template <class... T> concept SatFold = (same_v<T, int> || ...) || (T::value || ...);
template <class... T> concept SatFoldFlip = (loose_v<T> || ...) || (T::value || ...);
// The `&&` inside a fold's pattern is substituted with it: `T::value` is
// reached, not skipped, and stays charged.
template <class... T> concept FoldInner = ((same_v<T, long> && T::value) && ...);

// Own-region trait reads: only a structural trait qualifies. `Concrete`
// reads `same_v` over a class outside the key's arguments (identity only).
// The others read a trait whose value rests on that class's definition:
// `Layout` its layout (unproved, T3), `Defn` and `DefnNot` its default
// constructibility (`DT<long>` vs `DT<int>`, re-evaluated). They charge.
template <class T> concept Concrete = same_v<DT<long>, T> && T::value;
template <class T> concept Layout = loose_v<DT<long>> && T::value;
template <class T> concept Defn = dflt_v<DT<long>> && T::value;
template <class T> concept DefnNot = !dflt_v<DT<int>> && T::value;
// The deciding read selects among partial specializations.
template <class T> concept Partial = part_v<T, long> && T::value;
// The deciding read is spelled in a function body, not in the atom.
template <class T> concept Far = far() && T::value;

// The type-constraint fails, so the requires-clause is skipped.
template <class T> concept Long = same_v<T, long>;
template <Long T> requires (T::value) int pick(T) { return 1; }
long pick(...) { return 0; }

static_assert(!Clean<int>);
static_assert(!Or<int>);
static_assert(!Nested<int>);
static_assert(!Flip<int>);
static_assert(!FlipNested<int>);
static_assert(!Earlier<int>);
static_assert(Sat<int>);
static_assert(SatNested<int>);
static_assert(SatFlip<int>);
static_assert(SatFlipNested<int>);
static_assert(SatEarlier<int>);
static_assert(!Fold<int>);
static_assert(!FoldFlip<int>);
static_assert(SatFold<int>);
static_assert(SatFoldFlip<int>);
static_assert(!FoldInner<int>);
static_assert(!Concrete<int>);
static_assert(!Layout<int>);
static_assert(!Defn<int>);
static_assert(!DefnNot<int>);
static_assert(!Partial<int>);
static_assert(!Far<int>);
static_assert(__is_same(decltype(pick(0)), long));
