// A closure written in a partial specialization's argument list belongs to
// the partial specialization ([expr.prim.lambda.closure]/2). A key whose
// arguments name the closure prints the partial's arguments once: the
// closure's own mention of them is `<(enclosing arguments)>` (WP-5613).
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

template <class T, class = void> constexpr int hasv = 0;
template <class T>
constexpr int hasv<T, decltype((void)([](auto p) -> decltype(p.size) { return 0; }(dv<T>())))> = 1;
static_assert(hasv<S> == 1);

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
