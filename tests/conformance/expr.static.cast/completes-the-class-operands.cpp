// [expr.static.cast]/2, [temp.inst]/2: which class a `static_cast` to a
// reference completes when the operand is no class, an array or an incomplete
// class (an overload set is not here: WP-6451), and the cast forms of
// completes-the-class.cpp in `decltype`, in `sizeof` and evaluated. clang asks whether the operand's type is complete,
// then, only if it is, whether the referent is. An array of unknown bound is
// not complete and completes nothing; another array completes its element.
// The definition of `X<N>` defines the friend `flag(Tag<N>)`, whose deduced
// type makes `Seen<N>` true; every line uses its own `N`. WP-6353.
//@ expect: compile-ok
//@ args: -Wno-everything
//@ skip(gcc): completes nothing for an array, and the referent whatever the operand is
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
struct Undefined;
template <int N> struct X : Bs {
  friend auto flag(Tag<N>) { return 0; }
};
template <class T> T &lv();
template <class T> T &&xv();
template <class T> T pv();
template <class T> using Id = T;

// Each line: the value of the requirement, then whether it completed X<N>.
#define ROW(N, SAT, SEEN, ...)                                                \
  template <class U> concept C##N = requires { __VA_ARGS__; };                \
  static_assert(C##N<X<N>> == SAT);                                           \
  static_assert(Seen<N> == SEEN);
// Operands of no class type.
ROW(1, false, true, static_cast<U &>(lv<int>()))
ROW(2, false, true, static_cast<const U &>(lv<int>()))
ROW(3, false, true, static_cast<U &&>(lv<int>()))
ROW(4, false, true, static_cast<U &&>(xv<int>()))
ROW(5, false, true, static_cast<U &&>(pv<int>()))
ROW(6, false, true, static_cast<U &>(lv<U *>()))
ROW(7, false, true, static_cast<U &>(lv<void *>()))
ROW(8, false, true, static_cast<U &>(lv<U[2]>()))
ROW(9, false, true, static_cast<U &>(lv<U (*)[2]>()))
ROW(10, false, true, static_cast<U &>(lv<void()>()))
ROW(11, false, true, static_cast<int &>(lv<U>()))
ROW(12, false, true, static_cast<int &&>(lv<U>()))
// Arrays of known and of unknown bound.
ROW(13, true, true, static_cast<U (&)[2]>(lv<U[2]>()))
ROW(14, true, true, static_cast<const U (&)[2]>(lv<U[2]>()))
ROW(15, true, true, static_cast<U (&&)[2]>(lv<U[2]>()))
ROW(16, true, true, static_cast<U (&)[2][3]>(lv<U[2][3]>()))
ROW(17, false, true, static_cast<U (&)[2]>(lv<const U[2]>()))
ROW(18, false, true, static_cast<U (&)[2]>(lv<U[3]>()))
ROW(19, false, true, static_cast<U (&)[2]>(lv<int>()))
ROW(20, false, true, static_cast<int &>(lv<U[2]>()))
ROW(21, true, true, static_cast<U (&)[]>(lv<U[2]>()))
ROW(22, true, false, static_cast<U (&)[]>(lv<U[]>()))
ROW(23, true, false, static_cast<const U (&)[]>(lv<U[]>()))
ROW(24, true, false, static_cast<U (&&)[]>(lv<U[]>()))
ROW(25, true, false, static_cast<U (&)[][3]>(lv<U[][3]>()))
ROW(26, false, false, static_cast<U &>(lv<U[]>()))
ROW(27, false, false, static_cast<int &>(lv<U[]>()))
ROW(28, false, false, static_cast<U (&)[2]>(lv<U[]>()))
// The operand's type is complete, the referent of unknown bound is not.
ROW(32, false, false, static_cast<U (&)[]>(lv<int>()))
ROW(33, false, false, static_cast<U (&)[]>(lv<Bs>()))
ROW(34, false, false, static_cast<U (&&)[]>(xv<Bs>()))
// An operand of an incomplete class: the referent is not asked. For the
// rvalue reference it is, for its constructors, after that.
ROW(29, false, false, static_cast<U &>(lv<Undefined>()))
ROW(30, false, true, static_cast<U &&>(xv<Undefined>()))
ROW(31, false, true, static_cast<Undefined &>(lv<U>()))
// The C-style and functional casts are a reinterpret_cast then (g++ completes
// the referent).
ROW(35, true, false, (U &)lv<Undefined>())
ROW(36, true, false, Id<U &>(lv<Undefined>()))
ROW(37, true, true, (Undefined &)lv<U>())

// The cast in `decltype`, in `sizeof` and evaluated; `E` names the class.
#define CELLS(N, SEEN, ...)                                                   \
  namespace n##N {                                                            \
  namespace dt {                                                              \
  using E = X<N>;                                                             \
  using D = decltype(__VA_ARGS__);                                            \
  static_assert(Seen<N> == SEEN);                                             \
  }                                                                           \
  namespace so {                                                              \
  using E = X<N + 1>;                                                         \
  constexpr auto S = sizeof((void(__VA_ARGS__), 0));                                  \
  static_assert(Seen<N + 1> == SEEN);                                         \
  }                                                                           \
  namespace ev {                                                              \
  using E = X<N + 2>;                                                         \
  void f() { (__VA_ARGS__); }                                                 \
  static_assert(Seen<N + 2> == SEEN);                                         \
  }                                                                           \
  }
CELLS(100, true, static_cast<E &>(lv<E>()))
CELLS(110, true, static_cast<const E &>(lv<E>()))
CELLS(120, true, static_cast<Bs &>(lv<E>()))
CELLS(130, true, static_cast<E &>(lv<Bs>()))
CELLS(140, true, *static_cast<Bs *>(pv<E *>()))
CELLS(150, true, *static_cast<E *>(pv<Bs *>()))
CELLS(160, true, static_cast<E (&)[2]>(lv<E[2]>()))
CELLS(170, true, static_cast<E (&)[]>(lv<E[2]>()))
CELLS(180, false, static_cast<E (&)[]>(lv<E[]>()))
CELLS(190, false, (E &)lv<E>())
CELLS(200, false, Id<E &>(lv<E>()))
CELLS(210, true, (Bs &)lv<E>())
CELLS(220, true, (E &)lv<Bs>())
CELLS(230, true, (Un &)lv<E>())
CELLS(240, true, (E &)lv<Un>())
CELLS(250, true, *(Bs *)pv<E *>())
CELLS(260, true, *(Un *)pv<E *>())
CELLS(270, false, const_cast<E &>(lv<const E>()))
CELLS(280, false, reinterpret_cast<E &>(lv<Un>()))
CELLS(290, false, reinterpret_cast<Un &>(lv<E>()))
CELLS(300, true, dynamic_cast<E &>(lv<Bs>()))
CELLS(310, true, dynamic_cast<Bs &>(lv<E>()))
CELLS(320, true, dynamic_cast<Un &>(lv<E>()))
CELLS(400, false, (E &)lv<Undefined>())

// A pointer to the class, and the class by value.
#define VALUES(N, SEEN, ...)                                                  \
  namespace n##N {                                                            \
  namespace dt {                                                              \
  using E = X<N>;                                                             \
  using D = decltype(__VA_ARGS__);                                            \
  static_assert(Seen<N> == SEEN);                                             \
  }                                                                           \
  namespace ev {                                                              \
  using E = X<N + 2>;                                                         \
  void f() { (__VA_ARGS__); }                                                 \
  static_assert(Seen<N + 2> == SEEN);                                         \
  }                                                                           \
  }
VALUES(330, false, static_cast<E *>(pv<E *>()))
VALUES(340, false, (E *)pv<E *>())
VALUES(350, false, static_cast<void *>(pv<E *>()))
VALUES(360, false, static_cast<E *>(pv<void *>()))
VALUES(370, true, static_cast<E>(lv<E>()))
VALUES(380, true, (E)lv<E>())
VALUES(390, true, Id<E>(lv<E>()))
