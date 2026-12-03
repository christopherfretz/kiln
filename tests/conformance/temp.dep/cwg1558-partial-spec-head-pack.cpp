// CWG 1558 ([temp.alias], [temp.spec.partial.match]): partial-specialization
// head NTTP substitution cases verified against clang 19 and clang 22 (empty
// NTTP packs on class and variable partial specializations, pack-expansion
// NTTP types, dependent NTTP types with non-narrowing integral checks,
// instantiation-dependent member-pointer placeholder NTTPs, and reordered
// template parameters). GCC 16.1 diverges on empty NTTP packs and
// pack-expansion/reordered NTTPs in partial specializations, so this file
// compares against the clang oracle only.
//@ expect: compile-ok
//@ strict-diags
//@ args: -std=c++23

struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class...> using void_t = void;
template <class T, class U> using first_t = T;

#define I void_t<typename T::Nope>
#define OK void_t<typename T::X>

// 1. Empty NTTP pack on class and variable template partial specializations
// still substitutes `I *` and SFINAE-rejects (matching clang 19 & 22).
template <class T, void *...Ps> struct CPP { static constexpr int v = 1; };
template <class T, I *...Ps> struct CPP<T *, Ps...> { static constexpr int v = 2; };
static_assert(CPP<n::S *>::v == 1);
static_assert(CPP<n::S *, nullptr>::v == 1);

template <class T, void *...Ps> constexpr int vpp = 1;
template <class T, I *...Ps> constexpr int vpp<T *, Ps...> = 2;
static_assert(vpp<n::S *> == 1);
static_assert(vpp<n::S *, nullptr> == 1);

// 2. Pack-expansion NTTP type (`void_t<typename Ts::Nope>*... Ps`).
template <class...> struct Tuple {};
template <class U, void *...Ps> struct PE { static constexpr int v = 1; };
template <class... Ts, void_t<typename Ts::Nope> *...Ps>
struct PE<Tuple<Ts...>, Ps...> { static constexpr int v = 2; };
static_assert(PE<Tuple<n::S>, nullptr>::v == 1);
static_assert(PE<Tuple<>>::v == 2);

template <class U, void *...Ps> struct PEOk { static constexpr int v = 1; };
template <class... Ts, void_t<typename Ts::X> *...Ps>
struct PEOk<Tuple<Ts...>, Ps...> { static constexpr int v = 2; };
static_assert(PEOk<Tuple<n::S>>::v == 1);
static_assert(PEOk<Tuple<n::S>, nullptr>::v == 2);
static_assert(PEOk<Tuple<n::S>, nullptr, nullptr>::v == 1);
static_assert(PEOk<Tuple<>>::v == 2);
static_assert(PEOk<Tuple<>, nullptr>::v == 1);

// 3. Dependent NTTP type (`typename T::type N`) substituted and checked for
// non-narrowing value compatibility.
struct HasNone {};
struct HasInt { using type = int; };
struct HasDouble { using type = double; };
struct HasShort { using type = short; };
template <class T, int N = 0> struct Dep { static constexpr int v = 1; };
template <class T, typename T::type N> struct Dep<T *, N> { static constexpr int v = 2; };
static_assert(Dep<HasNone *, 0>::v == 1);
static_assert(Dep<HasInt *, 0>::v == 2);
static_assert(Dep<HasDouble *, 0>::v == 1);
static_assert(Dep<HasShort *, 0>::v == 2);
static_assert(Dep<HasShort *, 100000>::v == 1);

// 4. Placeholder member-pointer NTTP with an instantiation-dependent class.
struct M { int f; };
template <class T, auto P = &M::f> struct PM { static constexpr int v = 1; };
template <class T, auto (first_t<M, typename T::Nope>::*P)>
struct PM<T *, P> { static constexpr int v = 2; };
static_assert(PM<n::S *>::v == 1);

template <class T, auto P = &M::f> struct PMOk { static constexpr int v = 1; };
template <class T, auto (first_t<M, typename T::X>::*P)>
struct PMOk<T *, P> { static constexpr int v = 2; };
static_assert(PMOk<n::S *>::v == 2);

// 5. Reordered template parameters (`Rev<P, T*>`).
template <void *P, class T> struct Rev { static constexpr int v = 1; };
template <class T, I *P> struct Rev<P, T *> { static constexpr int v = 2; };
static_assert(Rev<nullptr, n::S *>::v == 1);

template <void *P, class T> struct RevOk { static constexpr int v = 1; };
template <class T, OK *P> struct RevOk<P, T *> { static constexpr int v = 2; };
static_assert(RevOk<nullptr, n::S *>::v == 2);
