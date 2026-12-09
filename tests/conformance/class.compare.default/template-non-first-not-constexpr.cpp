// [dcl.fct.def.default]/3: an out-of-line defaulted comparison operator of a
// class template is not defaulted on its first declaration, so it is not
// implicitly constexpr (WP-4977).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 16:15 error "static assertion expression is not an integral constant expression"
//@ diag: 16:25 note "non-constexpr function 'operator==' cannot be used in a constant expression"
//@ diag: 13:8 note "declared here"

template <class T> struct F {
  T x;
  bool operator==(const F &) const;
};
template <class T> bool F<T>::operator==(const F &) const = default;
static_assert(F<int>{1} == F<int>{1});
