// [expr.static.cast]/2, [namespace.std]/6: which library templates' bodies
// complete no class by a cast (std-move-completes-nothing.cpp): the seven clang
// treats as builtins, directly in `std`. The traits in the return type of
// `move_if_noexcept` do complete the class, and so do a function of another
// name or another place and what the caller does with the result (a base
// reference, a call operator). clang 19 and 22 agree on every line. WP-6353.
//@ expect: compile-ok
//@ skip(gcc): instantiates the bodies at the end of the unit
namespace std {
template <class T> struct remove_reference { using type = T; };
template <class T> struct remove_reference<T &> { using type = T; };
template <class T> using rr = typename remove_reference<T>::type;
template <bool, class A, class B> struct cond { using type = A; };
template <class A, class B> struct cond<false, A, B> { using type = B; };
template <class T> constexpr rr<T> &&move(T &&t) noexcept { return static_cast<rr<T> &&>(t); }
template <class T> constexpr T &&forward(rr<T> &t) noexcept { return static_cast<T &&>(t); }
template <class T, class U> constexpr rr<U> &&forward_like(U &&u) noexcept { return static_cast<rr<U> &&>(u); }
template <class T> constexpr typename cond<!__is_nothrow_constructible(T, T &&) && __is_constructible(T, const T &), const T &, T &&>::type move_if_noexcept(T &t) noexcept { return static_cast<T &&>(t); }
template <class T> constexpr const T &as_const(T &t) noexcept { return static_cast<const T &>(t); }
template <class T> constexpr T *addressof(T &t) noexcept { return __builtin_addressof(static_cast<T &>(t)); }
template <class T> constexpr T *__addressof(T &t) noexcept { return __builtin_addressof(static_cast<T &>(t)); }
template <class T> constexpr T &&other(T &t) noexcept { return static_cast<T &&>(t); }
inline namespace v { template <class T> constexpr T &&declval_like(T &t) noexcept { return static_cast<T &&>(t); } }
struct S { template <class T> static constexpr T &&move(T &t) { return static_cast<T &&>(t); } };
namespace sub { template <class T> constexpr T &&move(T &t) { return static_cast<T &&>(t); } }
}
namespace ns { template <class T> constexpr T &&move(T &t) { return static_cast<T &&>(t); }
inline namespace in { template <class T> constexpr T &&forward(T &t) { return static_cast<T &&>(t); } } }
template <int N> struct Tag { friend auto flag(Tag); };
template <int N> concept Seen = requires { flag(Tag<N>{}); };
struct Bs {}; inline void takes(Bs &&) {} 
template <int N> struct X : Bs { friend auto flag(Tag<N>) { return 0; } void operator()() {} };

#define ROW(N, SEEN, ...)                                                     \
  void k##N(X<N> &u) { __VA_ARGS__; }                                         \
  static_assert(Seen<N> == SEEN);
ROW(0, false, std::move(u))
ROW(1, false, std::forward<X<1>>(u))
ROW(2, false, std::forward_like<int>(u))
ROW(3, true, std::move_if_noexcept(u))
ROW(4, false, std::as_const(u))
ROW(5, false, std::addressof(u))
ROW(6, false, std::__addressof(u))
ROW(7, true, std::other(u))
ROW(8, true, std::declval_like(u))
ROW(9, true, std::S::move(u))
ROW(10, true, std::sub::move(u))
ROW(11, true, ns::move(u))
ROW(12, true, ns::forward(u))
ROW(13, true, takes(std::move(u)))
ROW(14, true, std::move(u)())
ROW(15, true, static_cast<Bs &&>(std::move(u)))
