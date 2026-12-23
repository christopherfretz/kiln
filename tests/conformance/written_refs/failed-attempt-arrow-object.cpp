// The row of a written `->` whose member access failed after it names the
// object the `->` was applied to ([expr.ref]/2, [over.ref]/1, spec/ast.md
// §18.14.12), whatever expression the failing check had at hand: `(builtin)`
// on a pointer or array, a row per call for a finished `operator->` chain,
// `(unresolved)` on anything else.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-attempt-arrow-object.refs

template <class...> using void_t = void;
template <class T> T dv() noexcept;

struct S { int size; };
struct NoArrow { int *ptr; };
struct ToS { S *operator->(); int *ptr; };
struct ToInt { int *operator->(); };

// (1) `template` before a member that is no template: the check has the whole
// access. `(builtin)` on `S *`, whose member is an `int`; `(unresolved)` on
// `NoArrow`, whose member is a pointer; the call on `ToS`.
template <class T, class = void> struct Tm { static constexpr bool v = false; };
template <class T> struct Tm<T, void_t<decltype(dv<T *>()->T::template size<int>)>> { static constexpr bool v = true; };
static_assert(!Tm<S>::v);
template <class T, class = void> struct TmObj { static constexpr bool v = false; };
template <class T> struct TmObj<T, void_t<decltype(dv<T &>()->T::template ptr<int>)>> { static constexpr bool v = true; };
static_assert(!TmObj<NoArrow>::v);
template <class T, class = void> struct TmChain { static constexpr bool v = false; };
template <class T> struct TmChain<T, void_t<decltype(dv<T &>()->S::template size<int>)>> { static constexpr bool v = true; };
static_assert(!TmChain<ToS>::v);
template <class T> concept TmSat = requires { dv<T *>()->T::template size<int>; };
template <class T> concept TmObjSat = requires { dv<T &>()->T::template ptr<int>; };
template <class T> concept TmChainSat = requires { dv<T &>()->S::template size<int>; };
static_assert(!TmSat<S> && !TmObjSat<NoArrow> && !TmChainSat<ToS>);
template <class T> auto tm(int) -> decltype(dv<T *>()->T::template size<int>);
template <class T> char tm(...);
template <class T> auto tm_obj(int) -> decltype(dv<T &>()->T::template ptr<int>);
template <class T> char tm_obj(...);
template <class T> auto tm_chain(int) -> decltype(dv<T &>()->S::template size<int>);
template <class T> char tm_chain(...);
static_assert(sizeof(tm<S>(0)) == 1 && sizeof(tm_obj<NoArrow>(0)) == 1 && sizeof(tm_chain<ToS>(0)) == 1);

// (2) A first type-name that is not the object's type: the check has the
// destructor expression. `(builtin)` on `int *`, `(unresolved)` on `int` and
// on a class with no `operator->`, the call on `ToInt`.
template <class T, class U, class = void> struct Dt { static constexpr bool v = false; };
template <class T, class U> struct Dt<T, U, void_t<decltype(dv<T *>()->U::~T())>> { static constexpr bool v = true; };
static_assert(Dt<int, int>::v);
static_assert(!Dt<int, long>::v);
template <class T, class U, class = void> struct DtObj { static constexpr bool v = false; };
template <class T, class U> struct DtObj<T, U, void_t<decltype(dv<T &>()->U::~T())>> { static constexpr bool v = true; };
static_assert(!DtObj<int, long>::v);
static_assert(!DtObj<NoArrow, long>::v);
template <class T, class U, class = void> struct DtChain { static constexpr bool v = false; };
template <class T, class U> struct DtChain<T, U, void_t<decltype(dv<T &>()->U::~U())>> { static constexpr bool v = true; };
static_assert(DtChain<ToInt, int>::v);
static_assert(!DtChain<ToInt, long>::v);
template <class T, class U> concept DtSat = requires { dv<T *>()->U::~T(); };
template <class T, class U> concept DtObjSat = requires { dv<T &>()->U::~T(); };
static_assert(!DtSat<int, long> && !DtObjSat<NoArrow, long>);
template <class T, class U> auto dt(int) -> decltype(dv<T *>()->U::~T());
template <class T, class U> char dt(...);
template <class T, class U> auto dt_obj(int) -> decltype(dv<T &>()->U::~T());
template <class T, class U> char dt_obj(...);
static_assert(sizeof(dt<int, long>(0)) == 1 && sizeof(dt_obj<NoArrow, long>(0)) == 1);

// (3) A destructor template-id looked up in the object's class: the object is
// converted twice, and the first conversion counts.
template <class T> struct C {};
struct ToC { C<int> *operator->(); };
template <class T, class = void> struct Dl { static constexpr bool v = false; };
template <class T> struct Dl<T, void_t<decltype(dv<T &>()->~C<long>())>> { static constexpr bool v = true; };
static_assert(!Dl<ToC>::v);
static_assert(!Dl<C<int> *>::v);
static_assert(!Dl<C<int>>::v);
template <class T, class = void> struct Dq { static constexpr bool v = false; };
template <class T> struct Dq<T, void_t<decltype(dv<T &>()->~Late<long>())>> { static constexpr bool v = true; };
struct HasLate { template <class U> struct Late {}; };
struct ToLate { HasLate *operator->(); };
static_assert(!Dq<ToLate>::v);
static_assert(!Dq<HasLate *>::v);
static_assert(!Dq<HasLate>::v);

// (4) An object that names a member function without calling it: the failed
// call is over the object, and the `->` is `(unresolved)` as the `*` of its
// `(*p).` twin.
struct M { S *f(); };
template <class T, class = void> struct Fn { static constexpr bool v = false; };
template <class T> struct Fn<T, void_t<decltype(dv<T *>()->f->nope)>> { static constexpr bool v = true; };
template <class T, class = void> struct FnStar { static constexpr bool v = false; };
template <class T> struct FnStar<T, void_t<decltype((*dv<T *>()->f).nope)>> { static constexpr bool v = true; };
template <class T, class = void> struct FnDot { static constexpr bool v = false; };
template <class T> struct FnDot<T, void_t<decltype(dv<T &>().f->nope)>> { static constexpr bool v = true; };
template <class T, class = void> struct FnDotStar { static constexpr bool v = false; };
template <class T> struct FnDotStar<T, void_t<decltype((*dv<T &>().f).nope)>> { static constexpr bool v = true; };
static_assert(!Fn<M>::v && !FnStar<M>::v && !FnDot<M>::v && !FnDotStar<M>::v);
template <class T> concept FnSat = requires { dv<T *>()->f->nope; };
template <class T> concept FnStarSat = requires { (*dv<T *>()->f).nope; };
static_assert(!FnSat<M> && !FnStarSat<M>);
template <class T> auto fn(int) -> decltype(dv<T &>().f->nope);
template <class T> char fn(...);
static_assert(sizeof(fn<M>(0)) == 1);

// (5) An object that failed itself: nothing was applied, so the outer `->`
// has no row.
struct Bad { Bad(int) = delete; void operator-() = delete; int size; };
template <class T, class = void> struct In { static constexpr bool v = false; };
template <class T> struct In<T, void_t<decltype(dv<T *>()->nope->more)>> { static constexpr bool v = true; };
template <class T, class = void> struct InNew { static constexpr bool v = false; };
template <class T> struct InNew<T, void_t<decltype((new T(1))->more)>> { static constexpr bool v = true; };
template <class T, class = void> struct InNeg { static constexpr bool v = false; };
template <class T> struct InNeg<T, void_t<decltype((-dv<T>())->more)>> { static constexpr bool v = true; };
template <class T, class = void> struct InCast { static constexpr bool v = false; };
template <class T> struct InCast<T, void_t<decltype(static_cast<T *>(1)->more)>> { static constexpr bool v = true; };
template <class T, class = void> struct InCall { static constexpr bool v = false; };
template <class T> struct InCall<T, void_t<decltype(dv<T>()()->more)>> { static constexpr bool v = true; };
static_assert(!In<Bad>::v && !InNew<Bad>::v && !InNeg<Bad>::v && !InCast<Bad>::v && !InCall<Bad>::v);
template <class T, class = void> struct InDtor { static constexpr bool v = false; };
template <class T> struct InDtor<T, void_t<decltype(dv<T *>()->nope->~T())>> { static constexpr bool v = true; };
static_assert(!InDtor<Bad>::v);
template <class T> concept InSat = requires { dv<T *>()->nope->more; };
static_assert(!InSat<Bad>);
template <class T> auto in(int) -> decltype(dv<T *>()->nope->more);
template <class T> char in(...);
static_assert(sizeof(in<Bad>(0)) == 1);
