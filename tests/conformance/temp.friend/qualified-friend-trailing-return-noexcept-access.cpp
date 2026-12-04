// [class.friend]/2, [temp.friend]/1, [except.spec]/12 (WP-4145):
// A qualified friend function template may name private members of the
// befriending class in its trailing return type and in its dynamic
// `noexcept(...)` specification (checked in the specialization's own friend
// access context during instantiation, without written-refs enabled).
//@ expect: compile-ok
//@ std: c++17

namespace ns {
template <class T> auto peek_field(const T& t) -> decltype(t.secret) {
  return t.secret;
}

template <class T>
auto peek_ne(const T& t) noexcept(noexcept(T::v)) -> decltype(t.secret) {
  return t.secret + T::v;
}

template <class T>
int peek_ne_member(const T& t) noexcept(noexcept(t.secret)) {
  return t.secret;
}
}  // namespace ns

struct Helper {
  template <class T>
  static auto peek(const T& t) noexcept(noexcept(T::v)) -> decltype(t.secret) {
    return t.secret + T::v;
  }
};

class Secret {
  static constexpr int v = 7;
  int secret = 5;

  template <class T> friend auto ns::peek_field(const T& t) -> decltype(t.secret);
  template <class T>
  friend auto ns::peek_ne(const T& t) noexcept(noexcept(T::v)) -> decltype(t.secret);
  template <class T>
  friend int ns::peek_ne_member(const T& t) noexcept(noexcept(t.secret));
  template <class T>
  friend auto Helper::peek(const T& t) noexcept(noexcept(T::v)) -> decltype(t.secret);
};

int check() {
  Secret s;
  static_assert(noexcept(ns::peek_ne(s)), "");
  static_assert(noexcept(ns::peek_ne_member(s)), "");
  static_assert(noexcept(Helper::peek(s)), "");
  return ns::peek_field(s) + ns::peek_ne(s) + ns::peek_ne_member(s) + Helper::peek(s);
}
