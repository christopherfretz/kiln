// [class.copy.assign], [namespace.udecl]/13, spec/ast.md §18.14.12 (WP-5031):
// Lazily declaring an implicit special member or inheriting constructor of a
// non-template class from inside an unrelated class template specialization
// pushes `SynthContext` so member overload-resolution attempts link to the
// non-template class's own written field type row (never a `spec-entry` owned
// by the enclosing template specialization), both within the same namespace
// and across distinct namespaces.
//@ expect: compile-ok
//@ std: c++17
//@ requires: clang<22
//@ args: -fkiln-written-ref-keys
//@ written-refs: lazy-implicit-special-struct-owner-compat19.refs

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

// Same-namespace lazy implicit copy assignment.
struct Holder {
  SRef tag;
};

template <class Pred>
struct IterPred {
  Pred p;
  IterPred &operator=(const IterPred &) = default;
};

// Cross-namespace lazy implicit copy assignment.
namespace ns_holder {
struct CrossHolder {
  SRef tag;
};
} // namespace ns_holder

namespace ns_iter {
template <class Pred>
struct CrossIterPred {
  Pred p;
  CrossIterPred &operator=(const CrossIterPred &) = default;
};
} // namespace ns_iter

// Lazy inheriting constructor deletion check inside a template instantiation.
struct DefBox {
  int x = 0;
  DefBox() = default;
  template <class T, class = ei_t<is_same<T, Str>::value>>
  DefBox(T &&) {}
};
struct InhBase {
  InhBase(int) {}
};
struct InhDerived : InhBase {
  using InhBase::InhBase;
  DefBox box;
};
template <class T>
struct MakeInh {
  static T make() { return T(1); }
};

void use(Holder h, ns_holder::CrossHolder ch) {
  IterPred<Holder> ip{h};
  ns_iter::CrossIterPred<ns_holder::CrossHolder> cip{ch};
  InhDerived d = MakeInh<InhDerived>::make();
  (void)ip;
  (void)cip;
  (void)d;
}
