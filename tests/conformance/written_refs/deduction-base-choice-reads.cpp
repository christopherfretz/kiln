// A failed Deduction key accounts a base-choice read its substitution makes
// (spec/ast.md §18.14.11). `SN<long>::mv` is found through `SN<long>`'s base,
// chosen by the unkeyed `noexcept(W<long>())`: with `W`'s noexcept over
// `sizeof(long)` the value flips and each deduction below succeeds. The read
// is queued until its holder closes; the recording `Deduction` scope the
// holder walk passes (here the signature extent's own deduction) takes it
// as it takes an immediate charge, so `fq` (the trailing return type) and
// `gq` (a default template argument) charge, and so does the keyed caller
// `RQ`. Control: `fc` reads a member through a fully keyed base choice and
// stays complete.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: deduction-base-choice-reads.refs

template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta { static constexpr int mv = 1; };
struct Other { static constexpr int mv = 2; };
template <class T> struct SN : Pick<noexcept(W<T>()), Meta, Other>::type {};
template <class T> struct SC : Pick<__is_same(T, short), Meta, Other>::type {};
template <bool B, class T> struct EI {};
template <class T> struct EI<true, T> { using type = T; };

// The trailing return type.
template <class T> auto fq(T) -> typename EI<SN<T>::mv == 1, int>::type;
long fq(...);
using Q1 = decltype(fq(1L));

// A default template argument.
template <class T, class = typename EI<SN<T>::mv == 1, int>::type> int gq(T);
long gq(...);
using Q2 = decltype(gq(1L));

// A keyed caller.
template <class T> using RQ = decltype(fq(T()));
using Q3 = RQ<long>;

// Control: a fully keyed base choice.
template <class T> auto fc(T) -> typename EI<SC<T>::mv == 1, int>::type;
long fc(...);
using C1 = decltype(fc(1L));
static_assert(__is_same(C1, long));
