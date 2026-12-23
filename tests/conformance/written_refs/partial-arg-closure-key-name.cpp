// A closure written in a partial specialization's argument list belongs to
// the partial specialization ([expr.prim.lambda.closure]/2). A key whose
// arguments name the closure prints the partial's arguments once: the
// closure's own mention of them is `<(enclosing arguments)>`, and that of the
// template parameter whose type or default argument it is written in is
// `(enclosing parameter)` (WP-5613).
// [temp.spec.partial.general], [temp.deduct.general]/9.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: partial-arg-closure-key-name.refs

template <class T> T dv();
struct S { int size; };
struct No {};

template <class T, class = void> struct has { static constexpr int v = 0; };
template <class T>
struct has<T, decltype((void)([](auto *p) -> decltype(p->size) {
                 return 0;
               }(dv<T *>())))> {
  static constexpr int v = 1;
};
static_assert(has<S>::v == 1);
static_assert(has<No>::v == 0);

template <class T, class = void> constexpr int hasv = 0;
template <class T>
constexpr int hasv<T, decltype((void)([](auto p) -> decltype(p.size) { return 0; }(dv<T>())))> = 1;
static_assert(hasv<S> == 1);
static_assert(hasv<No> == 0);

// A partial inside a partial: two argument lists are open at once.
template <class T, class = void> struct out {};
template <class T>
struct out<T, decltype((void)([](auto *p) -> decltype(p->size) { return 0; }(dv<T *>())))> {
  template <class U, class = void> struct in { static constexpr int v = 0; };
  template <class U>
  struct in<U, decltype((void)([](auto *p) -> decltype(p->size) { return 0; }(dv<U *>())))> {
    static constexpr int v = 1;
  };
};
static_assert(out<S>::in<S>::v == 1);
static_assert(out<S>::in<No>::v == 0);

// The arguments of an explicit specialization.
template <class U> constexpr int call(U, ...) { return 0; }
template <class U> constexpr auto call(U u, int) -> decltype(u((No *)nullptr)) { return 1; }
template <class U> constexpr int expl = 0;
template <>
constexpr int expl<decltype([](auto *p) -> decltype(p->size) { return 0; })> =
    call([](auto *p) -> decltype(p->size) { return 0; }, 0);

// The type of a template parameter, in a partial and in a signature.
template <class T, class = void> struct par { static constexpr int v = 0; };
template <class T>
struct par<T, decltype((void)([]<class X, decltype([](X *) { return 0; }) = {}>(
                  X *p) -> decltype(p->size) { return 0; }(dv<T *>())))> {
  static constexpr int v = 1;
};
static_assert(par<S>::v == 1);
static_assert(par<No>::v == 0);
template <class T>
constexpr auto sig(T *) -> decltype([]<class X, decltype([](X *) { return 0; }) = {}>(
                               X *p) -> decltype(p->size) { return 0; }(dv<T *>())) {
  return 1;
}
constexpr int sig(...) { return 0; }
static_assert(sig((S *)nullptr) == 1);
static_assert(sig((No *)nullptr) == 0);
