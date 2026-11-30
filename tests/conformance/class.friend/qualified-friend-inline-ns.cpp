// [dcl.meaning]/1, [namespace.qual], [namespace.def.general]/7: a qualified
// friend declaration naming a namespace searches that namespace and its inline
// namespace set in first-declaration order, matching the first corresponding
// declaration (as clang's CheckFunctionDeclaration over LookupQualifiedName).
//@ std: c++20

// 1. Function template: inline namespace declared before enclosing namespace -> picks I::peek.
namespace N1 {
inline namespace I {
template <class T> constexpr int peek(const T&);
}
template <class T> constexpr int peek(const T&);
class S {
  static constexpr int secret = 7;
  template <class T> friend constexpr int N1::peek(const T&);
};
template <class T> constexpr int I::peek(const T&) {
  if constexpr (requires { T::secret; }) return 1;
  else return 0;
}
template <class T> constexpr int peek(const T&) {
  if constexpr (requires { T::secret; }) return 2;
  else return 0;
}
} // namespace N1
static_assert(N1::I::peek(N1::S{}) == 1);

// 2. Function template: enclosing namespace declared before inline namespace -> picks N2::peek.
namespace N2 {
template <class T> constexpr int peek(const T&);
inline namespace I {
template <class T> constexpr int peek(const T&);
}
class S {
  static constexpr int secret = 7;
  template <class T> friend constexpr int N2::peek(const T&);
};
template <class T> constexpr int I::peek(const T&) {
  if constexpr (requires { T::secret; }) return 1;
  else return 0;
}
} // namespace N2
static_assert(N2::I::peek(N2::S{}) == 0);

// 3. Plain function: inline namespace declared before enclosing namespace -> picks I::peek.
namespace N3 {
class S;
inline namespace I {
constexpr int peek(const S&);
}
constexpr int peek(const S&);
class S {
  static constexpr int secret = 7;
  friend constexpr int N3::peek(const S&);
};
constexpr int I::peek(const S&) { return S::secret; }
} // namespace N3
static_assert(N3::I::peek(N3::S{}) == 7);

// 4. Plain function: enclosing namespace declared before inline namespace -> picks N4::peek.
namespace N4 {
class S;
constexpr int peek(const S&);
inline namespace I {
constexpr int peek(const S&);
}
class S {
  static constexpr int secret = 7;
  friend constexpr int N4::peek(const S&);
};
constexpr int peek(const S&) { return S::secret; }
} // namespace N4

// 5. Reopened inline namespace: N5::peek declared before I::peek -> picks N5::peek.
namespace N5 {
class S;
inline namespace I { void other(); }
constexpr int peek(const S&);
inline namespace I { constexpr int peek(const S&); }
class S {
  static constexpr int secret = 7;
  friend constexpr int N5::peek(const S&);
};
constexpr int peek(const S&) { return S::secret; }
} // namespace N5

// 6. Nested inline namespaces: N6::I1::I2::peek declared before N6::peek -> picks I1::I2::peek.
namespace N6 {
class S;
inline namespace I1 {
inline namespace I2 {
constexpr int peek(const S&);
}
}
constexpr int peek(const S&);
class S {
  static constexpr int secret = 7;
  friend constexpr int N6::peek(const S&);
};
constexpr int I1::I2::peek(const S&) { return S::secret; }
} // namespace N6
static_assert(N6::I1::I2::peek(N6::S{}) == 7);

// 7. Function template inside a class template: both orders.
namespace N7 {
inline namespace I {
template <class T> constexpr int peek(const T&);
}
template <class T> constexpr int peek(const T&);
template <class V> class S {
  static constexpr int secret = 7;
  template <class T> friend constexpr int N7::peek(const T&);
};
template <class T> constexpr int I::peek(const T&) {
  if constexpr (requires { T::secret; }) return 1;
  else return 0;
}
} // namespace N7
static_assert(N7::I::peek(N7::S<int>{}) == 1);

namespace N8 {
template <class T> constexpr int peek(const T&);
inline namespace I {
template <class T> constexpr int peek(const T&);
}
template <class V> class S {
  static constexpr int secret = 7;
  template <class T> friend constexpr int N8::peek(const T&);
};
template <class T> constexpr int I::peek(const T&) {
  if constexpr (requires { T::secret; }) return 1;
  else return 0;
}
} // namespace N8
static_assert(N8::I::peek(N8::S<int>{}) == 0);

// 8. Member function and class in an inline namespace.
namespace N9 {
class S;
inline namespace I {
struct C {
  constexpr int f(const S&);
};
struct D;
}
class S {
  static constexpr int secret = 7;
  friend constexpr int N9::C::f(const S&);
  friend struct N9::D;
};
constexpr int I::C::f(const S&) { return S::secret; }
struct I::D {
  static constexpr int get() { return S::secret; }
};
} // namespace N9
static_assert(N9::I::C{}.f(N9::S{}) == 7);
static_assert(N9::I::D::get() == 7);

// 9. Single candidate: only inline namespace or only enclosing namespace.
namespace N10 {
class S;
inline namespace I {
constexpr int peek(const S&);
template <class T> constexpr int tpeek(const T&);
}
class S {
  static constexpr int secret = 7;
  friend constexpr int N10::peek(const S&);
  template <class T> friend constexpr int N10::tpeek(const T&);
};
constexpr int I::peek(const S&) { return S::secret; }
template <class T> constexpr int I::tpeek(const T&) {
  if constexpr (requires { T::secret; }) return 1;
  else return 0;
}
} // namespace N10
static_assert(N10::I::peek(N10::S{}) == 7);
static_assert(N10::I::tpeek(N10::S{}) == 1);

namespace N11 {
class S;
constexpr int peek(const S&);
template <class T> constexpr int tpeek(const T&);
class S {
  static constexpr int secret = 7;
  friend constexpr int N11::peek(const S&);
  template <class T> friend constexpr int N11::tpeek(const T&);
};
constexpr int peek(const S&) { return S::secret; }
template <class T> constexpr int tpeek(const T&) {
  if constexpr (requires { T::secret; }) return 1;
  else return 0;
}
} // namespace N11
static_assert(N11::peek(N11::S{}) == 7);
static_assert(N11::tpeek(N11::S{}) == 1);
