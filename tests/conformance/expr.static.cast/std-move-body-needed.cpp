// [expr.static.cast]/2, [temp.inst]/5: clang leaves the body of `std::move`
// alone only when nothing needs it (std-move-completes-nothing.cpp). Its
// address (allowed before C++20), an explicit instantiation, a call after an
// `extern template`, an explicit specialization and a function that is no
// template have a body, whose cast completes the class. The rows are the orders
// in which kiln does so too; spec/sema.md "Which class a cast completes" names
// those in which only clang does (WP-6563). A lambda and a local class in a
// body nobody needs complete nothing. WP-6353.
//@ expect: compile-ok
//@ std: c++17
//@ args: -Wno-everything
//@ skip(gcc): instantiates the body of a called std::move at the end of the unit, and an explicit instantiation completes nothing
namespace std {
template <class T> struct remove_reference {
  using type = T;
};
template <class T> struct remove_reference<T &> {
  using type = T;
};
template <class T> using remove_reference_t = typename remove_reference<T>::type;
template <class T> constexpr remove_reference_t<T> &&move(T &&t) noexcept {
  return static_cast<remove_reference_t<T> &&>(t);
}
template <class T> constexpr T &&forward(remove_reference_t<T> &t) noexcept {
  auto l = [](remove_reference_t<T> &x) -> decltype(auto) { return static_cast<T &&>(x); };
  return l(t);
}
template <class T> constexpr T &&forward_like(remove_reference_t<T> &t) noexcept {
  auto l = [](auto &x) -> decltype(auto) { return static_cast<T &&>(x); };
  return l(t);
}
template <class T> constexpr const T &as_const(T &t) noexcept {
  struct L {
    static constexpr const T &f(T &x) { return static_cast<const T &>(x); }
  };
  return L::f(t);
}
template <class T> T *__addressof(T &t) noexcept { // not constexpr
  return __builtin_addressof(static_cast<T &>(t));
}
} // namespace std

template <int N> struct Tag {
  friend auto flag(Tag);
};
template <int N> struct X {
  friend auto flag(Tag<N>) { return 0; }
};
template <class T, class = void> struct Seen {
  static constexpr bool v = false;
};
template <class T> struct Seen<T, decltype((void)flag(T{}))> {
  static constexpr bool v = true;
};
#define SEEN(N, V) static_assert(Seen<Tag<N>>::v == V)

// The address, alone and after a call.
X<1> &&(*p1)(X<1> &) = std::move<X<1> &>;
SEEN(1, true);
X<2> &&c2(X<2> &x) { return std::move(x); }
X<2> &&(*p2)(X<2> &) = &std::move<X<2> &>;
SEEN(2, true);
X<3> &&(&p3)(X<3> &) = std::move<X<3> &>;
SEEN(3, true);
X<4> &&c4(X<4> &x) { return std::forward<X<4>>(x); } // the cast is in a lambda
X<4> &&(*p4)(X<4> &) = &std::forward<X<4>>;
SEEN(4, true);

// The address after an explicit instantiation declaration, and with a call
// before that.
extern template X<5> &&std::move<X<5> &>(X<5> &) noexcept;
X<5> &&(*p5)(X<5> &) = &std::move<X<5> &>;
SEEN(5, true);
X<12> &&c12(X<12> &x) { return std::move(x); }
extern template X<12> &&std::move<X<12> &>(X<12> &) noexcept;
X<12> &&(*p12)(X<12> &) = &std::move<X<12> &>;
SEEN(12, true);

// The address in an unevaluated operand and in a template that is never
// instantiated: with a call before or after it.
X<13> &&c13(X<13> &x) { return std::move(x); }
using D13 = decltype(&std::move<X<13> &>);
SEEN(13, true);
using D14 = decltype(&std::move<X<14> &>);
X<14> &&c14(X<14> &x) { return std::move(x); }
SEEN(14, true);
X<15> &&c15(X<15> &x) { return std::move(x); }
template <class T> void g15() { auto p = &std::move<X<15> &>; }
SEEN(15, true);
template <class T> void g16() { auto p = &std::move<X<16> &>; }
X<16> &&c16(X<16> &x) { return std::move(x); }
SEEN(16, true);

// An explicit instantiation definition: alone, after a call, after its
// declaration, and after the declaration and then a call.
template X<17> &&std::move<X<17> &>(X<17> &) noexcept;
SEEN(17, true);
X<18> &&c18(X<18> &x) { return std::move(x); }
template X<18> &&std::move<X<18> &>(X<18> &) noexcept;
SEEN(18, true);
extern template X<19> &&std::move<X<19> &>(X<19> &) noexcept;
template X<19> &&std::move<X<19> &>(X<19> &) noexcept;
SEEN(19, true);
extern template X<20> &&std::move<X<20> &>(X<20> &) noexcept;
X<20> &&c20(X<20> &x) { return std::move(x); }
template X<20> &&std::move<X<20> &>(X<20> &) noexcept;
SEEN(20, true);
// Of a function that is not constexpr, alone and after a call.
template X<21> *std::__addressof<X<21>>(X<21> &) noexcept;
SEEN(21, true);
X<22> *c22(X<22> &x) { return std::__addressof(x); }
template X<22> *std::__addressof<X<22>>(X<22> &) noexcept;
SEEN(22, true);

// A call after an explicit instantiation declaration completes the class; the
// declaration after a call, or alone, does not.
extern template X<23> &&std::move<X<23> &>(X<23> &) noexcept;
X<23> &&c23(X<23> &x) { return std::move(x); }
SEEN(23, true);
X<24> &&c24(X<24> &x) { return std::move(x); }
extern template X<24> &&std::move<X<24> &>(X<24> &) noexcept;
SEEN(24, false);
extern template X<25> &&std::move<X<25> &>(X<25> &) noexcept;
SEEN(25, false);

// An explicit specialization.
namespace std {
template <> constexpr X<6> &&move<X<6> &>(X<6> &t) noexcept { return static_cast<X<6> &&>(t); }
}
SEEN(6, true);

// Calls only; the casts stand in a lambda, a generic lambda and a local class.
X<8> &&c8(X<8> &x) { return std::move(x); }
SEEN(8, false);
X<9> &&c9(X<9> &x) { return std::forward<X<9>>(x); }
SEEN(9, false);
X<10> &&c10(X<10> &x) { return std::forward_like<X<10>>(x); }
SEEN(10, false);
const X<11> &c11(X<11> &x) { return std::as_const(x); }
SEEN(11, false);

// A function of the name that is no template.
namespace std {
inline X<7> &&move(X<7> &t) noexcept { return static_cast<X<7> &&>(t); }
}
SEEN(7, true);
