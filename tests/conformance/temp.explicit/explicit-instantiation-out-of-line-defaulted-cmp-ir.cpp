// [temp.explicit]/10, [dcl.fct.def.default]/5: an explicit instantiation
// definition of a class template emits `weak_odr` definitions for its
// out-of-line defaulted non-constexpr constructor, destructor, and equality
// comparison operator (all are user-provided) (WP-4977).
//@ expect: ir
//@ std: c++20

template <class T> struct G {
  T x;
  G();
  ~G();
  bool operator==(const G &) const;
};
template <class T> G<T>::G() = default;
template <class T> G<T>::~G() = default;
template <class T> bool G<T>::operator==(const G &) const = default;

template struct G<int>;
