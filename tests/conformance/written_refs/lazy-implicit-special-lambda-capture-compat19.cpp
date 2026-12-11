// [expr.prim.lambda.closure], [class.copy.assign], spec/ast.md §18.14.12 (WP-5031):
// A non-template lambda closure class whose implicit copy assignment operator
// is lazily declared while instantiating an unrelated class template specialization
// pushes `SynthKind::Declaring` so member overload-resolution attempts link to
// the closure's `LambdaCapture` row (pinned to the capture field) rather than
// attributing the attempt to the enclosing template specialization.
//@ expect: compile-ok
//@ std: c++17
//@ requires: clang<22
//@ args: -fkiln-written-ref-keys
//@ written-refs: lazy-implicit-special-lambda-capture-compat19.refs

struct Str {};
template <bool B, class T = void> struct ei {};
template <class T> struct ei<true, T> { using type = T; };
template <bool B, class T = void> using ei_t = typename ei<B, T>::type;
template <class A, class B> struct is_same { static constexpr bool value = false; };
template <class A> struct is_same<A, A> { static constexpr bool value = true; };

struct SRef {
  const char *Data = nullptr;
  SRef() = default;
  SRef(const SRef &) = default;
  template <class T>
  ei_t<is_same<T, Str>::value, SRef> &operator=(T &&) = delete;
};

template <class Pred>
struct IterPred {
  Pred p;
  explicit IterPred(Pred p) : p(p) {}
};

void use(SRef tag) {
  auto lam = [tag]() { (void)tag; };
  IterPred<decltype(lam)> ip(lam);
  (void)ip;
}
