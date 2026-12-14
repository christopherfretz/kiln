// [meta.rel], spec/ast.md §18.14.11, rule B (WP-5079).
// A derived-to-base conversion reads the selected bases through completion.
// Each H specialization's BaseClause key misses on the exception
// specification. The trait's alias key charges in either order and for
// either answer, including through indirect bases. Pure choices and a
// pointer identity conversion certify.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-trait-base-choice.refs

template <bool B> struct Flag { static constexpr bool value = B; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(long long)); };
template <bool B, class A, class C> struct Pick { using type = A; };
template <class A, class C> struct Pick<false, A, C> { using type = C; };
struct Meta {};
struct Other {};
template <class T, int N> struct H : Pick<noexcept(W<T>()), Meta, Other>::type {};
template <class T, int N> struct Mid : H<T, N> {};
template <class T, int N> struct Indirect : Mid<T, N> {};
template <class D> using ToMeta = Flag<__is_convertible(D*, Meta*)>;

using ColdFalse = ToMeta<Indirect<char, 0>>;
using ColdTrue = ToMeta<Indirect<long long, 0>>;
static_assert(sizeof(Indirect<char, 1>) > 0 && sizeof(Indirect<long long, 1>) > 0);
using WarmFalse = ToMeta<Indirect<char, 1>>;
using WarmTrue = ToMeta<Indirect<long long, 1>>;

struct D6 : H<char, 2> {};
struct D6Flip : H<long long, 2> {};
using DirectFalse = ToMeta<D6>;
using DirectTrue = ToMeta<D6Flip>;

template <class T, int N> struct CleanH : Pick<__is_same(T, long long), Meta, Other>::type {};
template <class T, int N> struct CleanMid : CleanH<T, N> {};
template <class T, int N> struct CleanIndirect : CleanMid<T, N> {};
using CleanColdFalse = ToMeta<CleanIndirect<char, 0>>;
using CleanColdTrue = ToMeta<CleanIndirect<long long, 0>>;
static_assert(sizeof(CleanIndirect<char, 1>) > 0 && sizeof(CleanIndirect<long long, 1>) > 0);
using CleanWarmFalse = ToMeta<CleanIndirect<char, 1>>;
using CleanWarmTrue = ToMeta<CleanIndirect<long long, 1>>;

template <class D> using Identity = Flag<__is_convertible(D*, D*)>;
using IdentityOnly = Identity<D6>;

static_assert(!ColdFalse::value && ColdTrue::value);
static_assert(!WarmFalse::value && WarmTrue::value);
static_assert(!DirectFalse::value && DirectTrue::value);
static_assert(!CleanColdFalse::value && CleanColdTrue::value);
static_assert(!CleanWarmFalse::value && CleanWarmTrue::value);
static_assert(IdentityOnly::value);
