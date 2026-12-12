// A partial specialization match whose written argument calls a function
// taking a class by value, with a scoped enumeration argument that no
// converting constructor of that class accepts, is a substitution failure
// in the immediate context ([temp.deduct.general]/8, [over.match.copy]/1):
// the failed key's root has a `failed` slot for that argument and the
// rest not reached, as for a class argument, rather than a call built
// over a recovered argument. The match proceeds to the next printer.
// A deleted or an inaccessible converting constructor fails the same way
// (WP-5119; reduced from real code).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-partial-converting-ctor.refs

template <class T> T &&declval();
template <class A, class B> constexpr bool same = false;
template <class A> constexpr bool same<A, A> = true;

template <class T, class E, class P, class... Ps> struct F : F<T, E, Ps...> {};
template <class T, class P, class... Ps>
struct F<T, decltype(P::PrintValue(declval<const T &>(), nullptr)), P, Ps...> {
  using type = P;
};

struct P2 { template <class T> static void PrintValue(const T &, int *); };
struct SV { SV(const char *); };
struct P1 { static void PrintValue(SV, int *); };
enum class X { a };
using R = F<X, void, P1, P2>::type;
static_assert(same<R, P2>);

struct DV { DV(X) = delete; };
struct P3 { static void PrintValue(DV, int *); };
using D = F<X, void, P3, P2>::type;
static_assert(same<D, P2>);

class PV { PV(X); };
struct P4 { static void PrintValue(PV, int *); };
using A = F<X, void, P4, P2>::type;
static_assert(same<A, P2>);
