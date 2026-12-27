// A failed attempt records the written `->` whose member access failed after
// it ([expr.ref]/2, [over.ref]/1, spec/ast.md §18.14.12): `(builtin)` on a
// pointer or array, `(unresolved)` on anything else; the `(*p).` twin has a
// row for its `*`. A `->` that was not applied has no row.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-attempt-arrow.refs

template <class...> using void_t = void;
template <class T> T &&dv() noexcept;

struct S { int size; void f(); template <class U> void g(); operator int(); S *next; };
struct No {};
struct Inc;
class Priv { int size; };
struct A1 { int size; };
struct A2 { int size; };
struct Amb : A1, A2 {};
struct ToS { S *operator->(); };
struct ToNo { No *operator->(); };
struct ToInt { int *operator->(); };
struct Chain { ToNo operator->(); };
struct ChainEnd { No operator->(); };
struct Del { S *operator->() = delete; };

// (1) The object is a pointer, an array or a class; the twin writes `*`.
template <class T, class = void> struct Arrow { static constexpr bool v = false; };
template <class T> struct Arrow<T, void_t<decltype(dv<T *>()->size)>> { static constexpr bool v = true; };
static_assert(Arrow<S>::v);
static_assert(!Arrow<No>::v);
static_assert(!Arrow<int>::v);
static_assert(!Arrow<void>::v);
static_assert(!Arrow<Inc>::v);
static_assert(!Arrow<Amb>::v);
static_assert(!Arrow<Priv>::v);
template <class T, class = void> struct Star { static constexpr bool v = false; };
template <class T> struct Star<T, void_t<decltype((*dv<T *>()).size)>> { static constexpr bool v = true; };
static_assert(Star<S>::v);
static_assert(!Star<No>::v);
static_assert(!Star<int>::v);
template <class T, class = void> struct Obj { static constexpr bool v = false; };
template <class T> struct Obj<T, void_t<decltype(dv<T &>()->size)>> { static constexpr bool v = true; };
static_assert(Obj<S *>::v);
static_assert(Obj<S[2]>::v);
static_assert(Obj<ToS>::v);
static_assert(!Obj<No *>::v);
static_assert(!Obj<No[2]>::v);
static_assert(!Obj<int[2]>::v);
static_assert(!Obj<int>::v);
static_assert(!Obj<S>::v);
static_assert(!Obj<No>::v);
static_assert(!Obj<ToNo>::v);
static_assert(!Obj<ToInt>::v);
static_assert(!Obj<Chain>::v);
static_assert(!Obj<ChainEnd>::v);
static_assert(!Obj<Del>::v);

// (2) The member forms.
template <class T, class = void> struct Call { static constexpr bool v = false; };
template <class T> struct Call<T, void_t<decltype(dv<T *>()->f())>> { static constexpr bool v = true; };
static_assert(Call<S>::v);
static_assert(!Call<No>::v);
template <class T, class = void> struct Templ { static constexpr bool v = false; };
template <class T> struct Templ<T, void_t<decltype(dv<T *>()->template g<int>())>> { static constexpr bool v = true; };
static_assert(Templ<S>::v);
static_assert(!Templ<No>::v);
template <class T, class = void> struct Qual { static constexpr bool v = false; };
template <class T> struct Qual<T, void_t<decltype(dv<T *>()->T::size)>> { static constexpr bool v = true; };
static_assert(Qual<S>::v);
static_assert(!Qual<No>::v);
template <class T, class = void> struct Conv { static constexpr bool v = false; };
template <class T> struct Conv<T, void_t<decltype(dv<T *>()->operator int())>> { static constexpr bool v = true; };
static_assert(Conv<S>::v);
static_assert(!Conv<No>::v);
template <class T, class = void> struct Dtor { static constexpr bool v = false; };
template <class T> struct Dtor<T, void_t<decltype(dv<T *>()->~S())>> { static constexpr bool v = true; };
static_assert(Dtor<S>::v);
static_assert(!Dtor<No>::v);
static_assert(!Dtor<int>::v);

// (3) An operand before and an operator after: the outer `->` of a failed
// inner one is not applied.
template <class T, class = void> struct Two { static constexpr bool v = false; };
template <class T> struct Two<T, void_t<decltype(dv<T *>()->next->size + 1)>> { static constexpr bool v = true; };
static_assert(Two<S>::v);
static_assert(!Two<No>::v);
template <class T, class = void> struct Sum { static constexpr bool v = false; };
template <class T> struct Sum<T, void_t<decltype((dv<T &>() + 1)->size)>> { static constexpr bool v = true; };
static_assert(Sum<S *>::v);
static_assert(!Sum<No *>::v);
static_assert(!Sum<int>::v);

// (4) The other kinds of key.
template <class T> using Al = decltype(dv<T *>()->size);
template <class T, class = void> struct ViaAlias { static constexpr bool v = false; };
template <class T> struct ViaAlias<T, void_t<Al<T>>> { static constexpr bool v = true; };
static_assert(!ViaAlias<No>::v);
template <class T, class = decltype(dv<T *>()->size)> struct Dflt {};
template <class T, class = void> struct ViaDefault { static constexpr bool v = false; };
template <class T> struct ViaDefault<T, void_t<Dflt<T>>> { static constexpr bool v = true; };
static_assert(!ViaDefault<No>::v);
template <class T, decltype(dv<T *>()->size) N> struct Nttp {};
template <class T, class = void> struct ViaNttp { static constexpr bool v = false; };
template <class T> struct ViaNttp<T, void_t<Nttp<T, 1>>> { static constexpr bool v = true; };
static_assert(!ViaNttp<No>::v);
template <class T> auto fn(int) -> decltype(dv<T *>()->size);
template <class T> char fn(...);
static_assert(sizeof(fn<No>(0)) == 1);
template <class T> concept Has = requires { dv<T *>()->size; };
static_assert(!Has<No>);
template <class T, auto> struct ParamType { static constexpr bool v = false; };
template <class T, decltype(dv<T *>()->size) N> struct ParamType<T, N> { static constexpr bool v = true; };
static_assert(ParamType<S, 1>::v);
static_assert(!ParamType<No, 1>::v);

// An attempt with no other written lookup than its `->` commits a key.
template <class T, class = void> struct Only { static constexpr bool v = false; };
template <class T> struct Only<T, decltype((*(T *)0)->~S())> { static constexpr bool v = true; };
static_assert(!Only<No>::v);
static_assert(!Only<No *>::v);

// (5) A match that succeeds although a requirement in it failed gains the
// `->` row, as it has the `*` row (see (9) for the other successful keys).
template <class T, bool> struct Req { static constexpr bool v = false; };
template <class T> struct Req<T, requires { dv<T *>()->nope; }> { static constexpr bool v = true; };
static_assert(Req<S, false>::v);
static_assert(!Req<S, true>::v);
template <class T, bool> struct ReqStar { static constexpr bool v = false; };
template <class T> struct ReqStar<T, requires { (*dv<T *>()).nope; }> { static constexpr bool v = true; };
static_assert(ReqStar<S, false>::v);

// (6) `->` not applied yet: a template argument, a qualifier or a conversion
// type after it failed first.
template <class T, class = void> struct LateArg { static constexpr bool v = false; };
template <class T> struct LateArg<T, void_t<decltype(dv<S *>()->template g<typename T::type>())>> { static constexpr bool v = true; };
static_assert(!LateArg<No>::v);
template <class T, class = void> struct LateQual { static constexpr bool v = false; };
template <class T> struct LateQual<T, void_t<decltype(dv<S *>()->T::type::size)>> { static constexpr bool v = true; };
static_assert(!LateQual<No>::v);
template <class T, class = void> struct LateConv { static constexpr bool v = false; };
template <class T> struct LateConv<T, void_t<decltype(dv<T *>()->operator typename T::type())>> { static constexpr bool v = true; };
static_assert(!LateConv<No>::v);

// (7) A member of the current instantiation that an instantiation finds in a
// dependent base instead ([temp.dep.type]/6) is refused before `->` is
// applied: `->` stays charged, whatever the object is.
struct Top { int m; void n(); };
struct Mid : virtual Top { int m; void n(); };
struct Other {};
template <class T> struct Ptr { T *operator->(); };
template <class B> struct D : virtual Top, B {
  template <class U> requires requires { dv<U>()->D::m; } static int h(int);
  template <class U> static char h(...);
  template <class U> requires requires { dv<U>()->D::n(); } static int i(int);
  template <class U> static char i(...);
};
constexpr unsigned long same_ptr = sizeof(D<Other>::h<D<Other> *>(0));
constexpr unsigned long same_obj = sizeof(D<Other>::h<Ptr<D<Other>>>(0));
constexpr unsigned long changed_ptr = sizeof(D<Mid>::h<D<Mid> *>(0));
constexpr unsigned long changed_obj = sizeof(D<Mid>::h<Ptr<D<Mid>>>(0));
constexpr unsigned long changed_call = sizeof(D<Mid>::i<Ptr<D<Mid>>>(0));

// (8) Using-declarations that expand to nothing: `->` names the operator the
// object has.
struct F { void f(int); };
template <class... B> struct E : B... {
  using B::f...;
  template <class U> requires requires { dv<U>()->E::f(1); } static int h(int);
  template <class U> static char h(...);
};
static_assert(sizeof(E<F>::h<E<F> *>(0)) == 4);
static_assert(sizeof(E<>::h<E<> *>(0)) == 1);
static_assert(sizeof(E<>::h<Ptr<E<>>>(0)) == 1);

// (9) As (5), for the other successful instantiations a failed requirement can
// stand in: each `->` has the row its `*` twin has.
template <bool> struct B {};
template <class T> using OkAl = B<requires { dv<T *>()->nope; }>;
template <class T> using OkAlStar = B<requires { (*dv<T *>()).nope; }>;
OkAl<S> ok_al;
OkAlStar<S> ok_al_star;
template <class T, bool b = requires { dv<T *>()->nope; }> struct OkDflt {};
template <class T, bool b = requires { (*dv<T *>()).nope; }> struct OkDfltStar {};
OkDflt<S> ok_dflt;
OkDfltStar<S> ok_dflt_star;
template <class T> struct OkBase : B<requires { dv<T *>()->nope; }> {};
template <class T> struct OkBaseStar : B<requires { (*dv<T *>()).nope; }> {};
OkBase<S> ok_base;
OkBaseStar<S> ok_base_star;
template <class T> concept Lacks = !requires { dv<T *>()->nope; };
template <class T> concept LacksStar = !requires { (*dv<T *>()).nope; };
static_assert(Lacks<S> && LacksStar<S>);
template <class T> constexpr bool ok_body() { return requires { dv<T *>()->nope; }; }
template <class T> constexpr bool ok_body_star() { return requires { (*dv<T *>()).nope; }; }
static_assert(!ok_body<S>() && !ok_body_star<S>());
