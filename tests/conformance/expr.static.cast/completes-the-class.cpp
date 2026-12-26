// [expr.static.cast]/2, [temp.inst]/2: which casts of a class template
// specialization, or of its base, a derived or an unrelated class, complete
// it. A `static_cast` of an lvalue to a reference, or of a glvalue to an
// rvalue reference, first asks whether the referent is derived from the
// operand's class, so it completes the class even when both are the same.
// C-style and functional casts are a `const_cast` before that. The definition
// of `X<N>` defines the friend `flag(Tag<N>)`, whose deduced type makes
// `Seen<N>` true; every line uses its own `N`. clang 19 and 22 and g++ 14 and
// 16 agree on every cast here but the array (g++ completes nothing there;
// kiln follows clang). Operands of no class type and arrays of other bounds:
// completes-the-class-operands.cpp. WP-6353.
//@ expect: compile-ok
//@ args: -Wno-everything
template <int N> struct Tag {
  friend auto flag(Tag);
};
template <int N> concept Seen = requires { flag(Tag<N>{}); };
struct Bs {
  int b = 0;
  virtual ~Bs();
};
struct Un {
  int n = 0;
  virtual ~Un();
};
template <int N> struct X : Bs {
  friend auto flag(Tag<N>) { return 0; }
};
template <class T> using Id = T;

// Each line: the value of the requirement, then whether it completed X<N>.
#define ROW(N, SAT, SEEN, ...)                                                \
  template <class U>                                                          \
  concept C##N = requires(U &u, const U &k, U *p, void *v, Bs &b, Un &n,      \
                          U &&(*xf)(), U (*pf)(), U(&ar)[2]) { __VA_ARGS__; }; \
  static_assert(C##N<X<N>> == SAT);                                           \
  static_assert(Seen<N> == SEEN);
ROW(1, true, true, static_cast<U &>(u))
ROW(2, true, true, static_cast<U &>((u)))
ROW(3, true, true, static_cast<const U &>(u))
ROW(4, true, true, static_cast<volatile U &>(u))
ROW(5, true, true, static_cast<U &&>(u))
ROW(6, true, true, static_cast<const U &>(k))
ROW(7, false, true, static_cast<U &>(k))
ROW(8, true, true, static_cast<U &&>(xf()))
ROW(9, true, false, static_cast<const U &>(xf()))
ROW(10, true, true, static_cast<U &&>(pf()))
ROW(11, true, true, static_cast<U (&)[2]>(ar))
ROW(12, true, true, static_cast<U>(u))
ROW(13, true, true, static_cast<Bs &>(u))
ROW(14, true, true, static_cast<U &>(b))
ROW(15, false, true, static_cast<Un &>(u))
ROW(16, false, true, static_cast<U &>(n))
ROW(17, true, false, static_cast<U *>(p))
ROW(18, true, false, static_cast<const U *>(p))
ROW(19, true, false, static_cast<U *&>(p))
ROW(20, true, true, static_cast<Bs *>(p))
ROW(21, true, true, static_cast<U *>(&b))
ROW(22, false, true, static_cast<Un *>(p))
ROW(23, true, false, static_cast<void *>(p))
ROW(24, true, false, static_cast<U *>(v))
ROW(25, true, false, static_cast<void>(u))
ROW(26, true, false, (U &)u)
ROW(27, true, false, (const U &)u)
ROW(28, true, false, (U &&)u)
ROW(29, true, false, (U &)k)
ROW(30, true, true, (U)u)
ROW(31, true, true, (Bs &)u)
ROW(32, true, true, (U &)b)
ROW(33, true, true, (Un &)u)
ROW(34, true, true, (U &)n)
ROW(35, true, false, (U *)p)
ROW(36, true, true, (Bs *)p)
ROW(37, true, true, (Un *)p)
ROW(38, true, false, (void *)p)
ROW(39, true, false, (U *)v)
ROW(40, true, false, (void)u)
ROW(41, true, false, Id<U &>(u))
ROW(42, true, false, Id<const U &>(u))
ROW(43, true, false, Id<U &&>(u))
ROW(44, true, false, Id<U &>(k))
ROW(45, true, true, Id<U>(u))
ROW(46, true, true, Id<Bs &>(u))
ROW(47, true, true, Id<U &>(b))
ROW(48, true, true, Id<Un &>(u))
ROW(49, true, true, Id<U &>(n))
ROW(50, true, false, Id<U *>(p))
ROW(51, true, true, Id<Bs *>(p))
ROW(52, true, true, Id<Un *>(p))
ROW(53, true, false, Id<void *>(p))
ROW(54, true, false, Id<U *>(v))
ROW(55, true, false, Id<void>(u))
ROW(56, true, false, const_cast<U &>(k))
ROW(57, true, false, const_cast<U &&>(u))
ROW(58, true, false, const_cast<U *>(p))
ROW(59, false, false, const_cast<Un &>(u))
ROW(60, false, false, const_cast<Bs &>(u))
ROW(61, false, false, const_cast<U>(u))
ROW(62, true, false, reinterpret_cast<U &>(u))
ROW(63, true, false, reinterpret_cast<Un &>(u))
ROW(64, true, false, reinterpret_cast<Bs &>(u))
ROW(65, true, false, reinterpret_cast<U &>(n))
ROW(66, true, false, reinterpret_cast<Un *>(p))
ROW(67, true, false, reinterpret_cast<U *>(v))
ROW(68, true, true, dynamic_cast<U &>(u))
ROW(69, true, true, dynamic_cast<Bs &>(u))
ROW(70, true, true, dynamic_cast<U &>(b))
ROW(71, true, true, dynamic_cast<U *>(p))
ROW(72, true, true, dynamic_cast<void *>(p))
ROW(73, true, true, dynamic_cast<Un &>(u))
ROW(74, false, false, dynamic_cast<U>(u))
ROW(75, true, false, u)
ROW(76, true, true, sizeof(u))

// The casts to the same class evaluated in a function, in a function template's
// body, as a user-written `move` and `forward`, and in `decltype`.
#define EVAL(N, SEEN, ...)                                                    \
  void e##N(X<N> &u, X<N> *p, X<N> &&(*xf)()) { (__VA_ARGS__); }              \
  static_assert(Seen<N> == SEEN);
EVAL(101, true, static_cast<X<101> &>(u))
EVAL(102, true, static_cast<X<102> &&>(u))
EVAL(103, false, static_cast<const X<103> &>(xf()))
EVAL(104, false, static_cast<X<104> *>(p))
EVAL(105, false, (X<105> &)u)
EVAL(106, false, Id<X<106> &>(u))
EVAL(107, false, const_cast<X<107> &>(u))
EVAL(108, false, reinterpret_cast<X<108> &>(u))

#define TYPE(N, SEEN, ...)                                                    \
  extern X<N> u##N;                                                           \
  using D##N = decltype(__VA_ARGS__);                                         \
  static_assert(Seen<N> == SEEN);
TYPE(109, true, static_cast<X<109> &>(u109))
TYPE(110, true, static_cast<X<110> &&>(u110))
TYPE(111, false, (X<111> &)u111)
TYPE(112, false, Id<X<112> &>(u112))
TYPE(113, false, const_cast<X<113> &>(u113))
TYPE(114, false, reinterpret_cast<X<114> &>(u114))

template <class T> struct Strip {
  using type = T;
};
template <class T> struct Strip<T &> {
  using type = T;
};
template <class T> using StripT = typename Strip<T>::type;
template <class T> constexpr StripT<T> &&mv(T &&t) {
  return static_cast<StripT<T> &&>(t);
}
template <class T> constexpr T &&fwd(StripT<T> &t) {
  return static_cast<T &&>(t);
}
template <class T> constexpr decltype(auto) mvd(T &&t) {
  return static_cast<StripT<T> &&>(t);
}
// The qualified name keeps argument-dependent lookup, which completes the
// class by itself, out of it. clang instantiates a `constexpr` function where
// it is called; g++ only does for a deduced return type, so its answers for
// 201 to 203 come later than the assertion.
EVAL(201, true, ::mv(u))
EVAL(202, true, ::fwd<X<202>>(u))
EVAL(203, true, ::fwd<X<203> &>(u))
EVAL(204, true, ::mvd(u))
// In a requirement only a deduced return type needs the body.
ROW(205, true, false, ::mv(u))
ROW(206, true, true, ::mvd(u))

// A class that is only declared: the cast stays valid.
template <int N> struct Undefined;
template <class U>
concept CastsUndefined = requires(U &u) {
  static_cast<U &>(u);
  static_cast<U &&>(u);
  static_cast<const U &>(u);
};
static_assert(CastsUndefined<Undefined<1>>);
struct Declared;
static_assert(CastsUndefined<Declared>);
Declared &same(Declared &d) { return static_cast<Declared &>(d); }
