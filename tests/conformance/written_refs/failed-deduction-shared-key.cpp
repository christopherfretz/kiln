// Each failed call substitutes the signature again, with closures of its own.
// The attempts with equal arguments share one key, which names the closure by
// its place in the signature; other arguments are another attempt (WP-5613,
// spec/ast.md 18.14.1).
// [temp.deduct.general]/8, [expr.prim.lambda.closure]/2.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-deduction-shared-key.refs

template <class T> T dv();
struct S { using type = S; };
struct Q { using type = Q; };

// A name that no row can hold: no key, whose header has the closure.
template <class T>
constexpr auto lost(T t) -> decltype([]<class U>(U) -> decltype(sizeof(int[requires { dv<U *>()->U::nope::~nope(); } ? 1 : -1])) { return 0; }(t)) {
  return 1;
}
constexpr int lost(...) { return 0; }
static_assert(lost(S{}) == 0);
static_assert(lost(S{}) == 0);
static_assert(lost(Q{}) == 0);

// An ordinary member, in the second closure of the signature.
template <class T>
constexpr auto memb(T *t) -> decltype([](auto *p) -> decltype(p->~T()) {}(t),
                                      [](auto *p) -> decltype(p->nope) { return 0; }(t)) {
  return 1;
}
constexpr int memb(...) { return 0; }
static_assert(memb((S *)nullptr) == 0);
static_assert(memb((S *)nullptr) == 0);
static_assert(memb((Q *)nullptr) == 0);

// A closure of the closure's own head is an argument of the failed call.
template <class T>
constexpr auto head(T *t) -> decltype([]<class U, class V = decltype([](U *) { return 0; })>(
                                          U *p) -> decltype(p->nope) { return 0; }(t)) {
  return 1;
}
constexpr int head(...) { return 0; }
static_assert(head((S *)nullptr) == 0);
static_assert(head((S *)nullptr) == 0);

// A closure in the exception specification is made at each use of it.
template <class T>
constexpr int nx(T *t) noexcept(sizeof([](T *p) { return 0; }(t)) != 0) { return 1; }
static_assert(nx((S *)nullptr) + nx((S *)nullptr) == 2);
static_assert(noexcept(nx((S *)nullptr)));

// A closure in an attribute of a closure's parameter, with another argument
// between the two equal calls.
struct Good { int size; };
template <class T>
constexpr auto attr(T *) -> decltype((void)([]<class X>(X *p, [[gnu::aligned(sizeof([](auto *q) -> decltype(q->size) { return 1; }((X *)nullptr)))]] int n = 0) { return 0; }(dv<T *>())), 0) {
  return 1;
}
constexpr int attr(...) { return 0; }
const int attr1 = attr((S *)nullptr), attr2 = attr((Good *)nullptr), attr3 = attr((S *)nullptr);
