// The trailing clause of a constructor template of a class template at
// namespace scope reads the class's argument for `T` in every requirement,
// also after one on its own parameter `y`: kiln had the constructor
// template's argument there and stopped (WP-5676).
//@ std: c++20
struct Y { static constexpr bool v = true; int f() const; };
template <class T> struct G {
  template <class S> G(T, S) requires (requires(T y) { y.f(); requires T::v; }) {}
};
G g{Y(), 1};
static_assert(__is_same(decltype(g), G<Y>));
