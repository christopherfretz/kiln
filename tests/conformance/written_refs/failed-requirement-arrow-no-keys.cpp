// With substitution keys off, an instantiation that succeeds although a
// requirement in it failed has the `spec=` row of the failed access's `->`
// (spec/ast.md §18.14.12), as its `(*p).` twin has the `*` row. See
// failed-attempt-arrow.cpp (5) and (9) for the same forms with keys on.
//@ std: c++20
//@ written-refs: failed-requirement-arrow-no-keys.refs

template <class T> T &&dv() noexcept;
struct S { int size; };
template <bool> struct B {};

// A partial specialization match: its rows are keyed only, so neither twin has
// one here.
template <class T, bool> struct Match { static constexpr bool v = false; };
template <class T> struct Match<T, requires { dv<T *>()->nope; }> { static constexpr bool v = true; };
static_assert(Match<S, false>::v);
template <class T, bool> struct MatchStar { static constexpr bool v = false; };
template <class T> struct MatchStar<T, requires { (*dv<T *>()).nope; }> { static constexpr bool v = true; };
static_assert(MatchStar<S, false>::v);

// An alias.
template <class T> using Al = B<requires { dv<T *>()->nope; }>;
template <class T> using AlStar = B<requires { (*dv<T *>()).nope; }>;
Al<S> al;
AlStar<S> al_star;

// A default argument.
template <class T, bool b = requires { dv<T *>()->nope; }> struct Dflt {};
template <class T, bool b = requires { (*dv<T *>()).nope; }> struct DfltStar {};
Dflt<S> dflt;
DfltStar<S> dflt_star;

// A base clause.
template <class T> struct Base : B<requires { dv<T *>()->nope; }> {};
template <class T> struct BaseStar : B<requires { (*dv<T *>()).nope; }> {};
Base<S> base;
BaseStar<S> base_star;

// A satisfied constraint.
template <class T> concept Lacks = !requires { dv<T *>()->nope; };
template <class T> concept LacksStar = !requires { (*dv<T *>()).nope; };
static_assert(Lacks<S> && LacksStar<S>);

// A function body.
template <class T> constexpr bool body() { return requires { dv<T *>()->nope; }; }
template <class T> constexpr bool body_star() { return requires { (*dv<T *>()).nope; }; }
static_assert(!body<S>() && !body_star<S>());

// The object is a class without the operator: an `(unresolved)` operator is
// recorded under a key only, so neither twin has a row here.
template <class T> constexpr bool object() { return requires { dv<T &>()->size; }; }
template <class T> constexpr bool object_star() { return requires { (*dv<T &>()).size; }; }
static_assert(!object<S>() && !object_star<S>());
