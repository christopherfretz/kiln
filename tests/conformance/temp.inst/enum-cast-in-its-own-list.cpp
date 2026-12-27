// [dcl.enum]/6, [temp.deduct]/8: an unscoped enumeration without a fixed
// underlying type is incomplete until its closing brace, so in its own
// instantiated list a cast of another type to it, `M()`, `M{...}` and a call
// that returns it are substitution failures. A pointer to it is fine, and so
// is a cast of an operand that has the type already
// (`enum-same-type-cast-in-its-own-list-run.cpp`). After the brace each of
// them is valid. WP-5944.
//@ std: c++20
//@ expect: compile-ok
//@ skip(gcc): an error, not a failed deduction, for a cast in the list
template <class M> M make();
template <class M> constexpr auto convert(int i) -> decltype(static_cast<M>(i), 5) { return 5; }
template <class M> constexpr int convert(...) { return 7; }

template <class T> struct Fn { enum M { X = 1, Y = requires { M(0); } ? 7 : 2 }; };
template <class T> struct Brace { enum M { X = 1, Y = requires { M{}; } ? 7 : 2 }; };
template <class T> struct Static { enum M { X = 1, Y = requires { static_cast<M>(1); } ? 7 : 2 }; };
static_assert(Fn<int>::Y == 2 && Brace<int>::Y == 2 && Static<int>::Y == 2);

template <class T> struct Rest {
  enum M {
    Value = requires { M(); } ? 7 : 2,
    CStyle = requires { (M)1; } ? 7 : 2,
    Const = requires { static_cast<const M>(1); } ? 7 : 2,
    Same = requires { M(Value); } ? 7 : 2,
    List = requires { M{Value}; } ? 7 : 2,
    Call = requires { make<M>(); } ? 7 : 2,
    Pointer = requires { static_cast<M *>(nullptr); (M *)nullptr; } ? 7 : 2,
    Reference = requires(M *p) { static_cast<M &>(*p); } ? 7 : 2,
    Deduced = convert<M>(0)
  };
  static constexpr bool after = requires { M(0); M(); M{}; static_cast<M>(1); make<M>(); };
};
static_assert(Rest<int>::Value == 2 && Rest<int>::CStyle == 2 && Rest<int>::Const == 2);
static_assert(Rest<int>::Same == 2 && Rest<int>::List == 2 && Rest<int>::Call == 2);
static_assert(Rest<int>::Pointer == 7 && Rest<int>::Reference == 7);
static_assert(Rest<int>::Deduced == 7 && Rest<int>::after);

template <class T> constexpr int block() {
  enum M { X = 1, Y = requires { M(0); } ? 7 : 2, Z = requires { M{}; } ? 7 : 2 };
  return Y * 100 + Z * 10 + requires { M(0); M{}; };
}
static_assert(block<int>() == 221);

template <class T> struct Fixed {
  enum M : int { X = 1, Y = requires { M(0); M{}; static_cast<M>(1); make<M>(); } ? 7 : 2 };
  enum class S { X = 1, Y = requires { S(0); S{}; static_cast<S>(1); make<S>(); } ? 7 : 2 };
};
static_assert(Fixed<int>::Y == 7 && int(Fixed<int>::S::Y) == 7);
