//@ std: c++23
//@ verify
// [class.access], [class.friend]/2, [temp.alias] (WP-4827): an access-checked
// alias template used outside and inside a friend class must produce the same
// single private-access error with and without -fkiln-written-ref-keys (both
// declaration orders).

class Priv1 {
  using X = int; // expected-note {{implicitly declared private here}}
  friend struct F1;
};
template <class T> struct Wrap { using type = T; };
template <class T>
using A1 = typename Wrap<typename T::X>::type; // expected-error {{'X' is a private member of 'Priv1'}}

A1<Priv1> bad1;
struct F1 {
  A1<Priv1> ok1;
};

class Priv2 {
  using X = int; // expected-note {{implicitly declared private here}}
  friend struct F2;
};
template <class T>
using A2 = typename Wrap<typename T::X>::type; // expected-error {{'X' is a private member of 'Priv2'}}

struct F2 {
  A2<Priv2> ok2;
};
A2<Priv2> bad2;
