// [namespace.std]/6: positive controls — direct calls, 3-arg std::move,
// unparenthesized template-id unevaluated contexts, SFINAE, requires, and
// non-std / nested / member / other std functions remain addressable.
//@ std: c++23
//@ expect: compile-ok
//@ strict-diags
#include <algorithm>
#include <memory>
#include <typeinfo>
#include <utility>

namespace my {
template <class T> T&& move(T&& x) noexcept { return static_cast<T&&>(x); }
}

namespace std {
namespace inner {
template <class T> T&& move(T&& x) noexcept { return static_cast<T&&>(x); }
}
struct S {
  template <class T> static T&& move(T&& x) noexcept { return static_cast<T&&>(x); }
};
void other_std_fn();
}

template <auto F> struct Y {};

template <class T, class = decltype(&std::move<T&>)> constexpr int sfinae_amp(int) { return 1; }
template <class T> constexpr int sfinae_amp(...) { return 2; }
static_assert(sfinae_amp<int>(0) == 2);

template <class T, class = Y<&std::move<T&>>> constexpr int sfinae_nttp(int) { return 1; }
template <class T> constexpr int sfinae_nttp(...) { return 2; }
static_assert(sfinae_nttp<int>(0) == 2);

template <class T> constexpr bool req_dep_amp = requires { &std::move<T&>; };
static_assert(!req_dep_amp<int>);

constexpr bool req_bare_tid = requires { std::move<int&>; };
static_assert(req_bare_tid);

constexpr bool req_paren_tid = requires { (std::move<int&>); };
static_assert(!req_paren_tid);

int direct_calls(int v) {
  int&& a = std::move(v);
  int&& b = (std::move)(v);
  int&& c = (std::move<int&>)(v);
  int&& d = ((std::move<int&>))(v);
  int&& e = std::forward<int>(v);
  const int& f = std::as_const(v);
  int&& g = std::move_if_noexcept(v);
  int* h = std::addressof(v);
  int* i = std::__addressof(v);
  int&& j = std::forward_like<int>(v);
  return a + b + c + d + e + f + g + *h + *i + j;
}

void addressable_controls() {
  // 3-argument <algorithm> std::move is addressable.
  auto p_algo = &std::move<int*, int*>;
  // Non-std, non-inline nested namespace, member function, and other std fn.
  auto p_my = &my::move<int&>;
  auto p_inner = &std::inner::move<int&>;
  auto p_mem = &std::S::move<int&>;
  auto p_other = &std::other_std_fn;
  // Unparenthesized template-id in unevaluated operands matches clang.
  using T = decltype(std::move<int&>);
  constexpr bool ne = noexcept(std::move<int&>);
  (void)typeid(std::move<int&>);
  (void)p_algo; (void)p_my; (void)p_inner; (void)p_mem; (void)p_other; (void)ne;
  T* unused = nullptr;
  (void)unused;
}
