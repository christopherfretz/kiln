// C++26 [basic.lookup.argdep]/3.3 Note 3 (P2841R7):
// "Constant template arguments, variable template template arguments, and
// concept template arguments do not contribute to the set of associated
// entities."
//@ expect: compile-ok
//@ requires: clang>=22
namespace var_ns {
template <class T> constexpr int V = 1;
template <class X> char pick_v(X);
} // namespace var_ns

namespace var_inl {
inline namespace v1 {
template <class T> constexpr int InlV = 1;
} // namespace v1
template <class X> char pick_vi(X);
} // namespace var_inl

namespace con_ns {
template <class T> concept C = true;
template <class X> short pick_c(X);
} // namespace con_ns

namespace con_inl {
inline namespace v1 {
template <class T> concept InlC = true;
} // namespace v1
template <class X> short pick_ci(X);
} // namespace con_inl

namespace other {
template <template <class> auto V> struct WVar {};
template <template <class> concept C> struct WCon {};
} // namespace other

int pick_v(...);
int pick_vi(...);
int pick_c(...);
int pick_ci(...);

static_assert(__is_same(decltype(pick_v(other::WVar<var_ns::V>{})), int));
static_assert(__is_same(decltype(pick_vi(other::WVar<var_inl::v1::InlV>{})), int));
static_assert(__is_same(decltype(pick_c(other::WCon<con_ns::C>{})), int));
static_assert(__is_same(decltype(pick_ci(other::WCon<con_inl::v1::InlC>{})), int));
