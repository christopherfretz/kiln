// Member class templates deduced in the class the qualifier names; for the
// precompiled header and the module interface.
struct Y { char c[3]; };
struct Z { char c[2]; };
template <class O> struct P {
  template <class T> requires(sizeof(O) >= 1) struct R { int v = 100 + sizeof(O); R(T) {} };
  template <class T> requires(sizeof(O) == 3) struct S { int v = 100 + sizeof(O); S(T) {} };
  template <class T> requires(sizeof(T) == 2) struct U { int v = 100 + sizeof(O); U(T) {} };
};
template <class O> struct P<O *> {
  template <class T> requires(sizeof(O) >= 1) struct R { int v = 200 + sizeof(O); R(T) {} };
  template <class T> requires(sizeof(O) == 8) struct S { int v = 200 + sizeof(O); S(T) {} };
  template <class T> requires(sizeof(T) == 2) struct U { int v = 200 + sizeof(O); U(T) {} };
};
template <> struct P<unsigned long> {
  template <class T> requires(sizeof(T) == 2) struct R { int v = 300; R(T) {} };
};
template <class Q> struct Members {
  static constexpr int n = 1;
  static inline P<Q *>::R partial = Z{};
  static inline const P<Q &&>::R reference{Z{}};
  static inline P<Q[4]>::R array = Z{};
  static inline P<decltype(sizeof(Q))>::R explicit_one = Z{};
  static inline P<Q *>::U own_argument = Z{};
  static inline P<Q>::R same = Z{};
  static int allocated() { return (new P<Q *>::R(Z{}))->v; }
  static int known() { return P<decltype(n)>::R(Z{}).v; }
  static constexpr bool requires_known = requires { P<decltype(n)>::R(Z{}); };
  static constexpr bool drops_out = requires { new P<Q *>::S(Z{}); };
};
