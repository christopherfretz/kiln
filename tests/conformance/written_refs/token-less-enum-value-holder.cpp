// The holder of a token-less row in the value of an enumerator of an
// instantiated enumeration (spec/ast.md §18.15.1, WP-5944): the pattern's
// enumerator, for a member enumeration defined with its class (unscoped,
// with a fixed type, out of class, and scoped in a local class). Not yet
// (WP-5991): the last conversion of a value to an underlying type that is
// not fixed (`in=` the class), a scoped member enumeration of a class
// template, defined when required (`in=` the enumeration), and a
// block-scope enumeration (`in=` the function).
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu
//@ written-refs: token-less-enum-value-holder.refs

struct Conv { constexpr Conv(int) {} constexpr operator long() const { return 1; } };
template <class T> struct Unscoped { enum M { X = T(2) + 1, Y = X * 2.0 > 1 }; };
template struct Unscoped<int>;
template <class T> struct Fixed { enum M : long { X = T(2) + 1, Y = X * 2.0 > 1, Z = Conv(T(1)) }; };
template struct Fixed<int>;
template <class T> struct Out { enum M : long; };
template <class T> enum Out<T>::M : long { X = T(2) + 1, Y = X * 2.0 > 1 };
template struct Out<int>;
template <class U> struct Outer {
  template <class T> struct In { enum M : long { X = T(2) + U(1) }; };
};
template struct Outer<char>::In<int>;
template <class T> int local() {
  struct L { enum M : long { X = T(2) + 1 }; enum class S { X = T(2) * 2.0 > 1 }; };
  return 0;
}
template int local<int>();
// The rows of a lambda's body are its own.
template <class T> struct Lam { enum M : long { X = [](auto t) { return t * 2.0; }(T(1)) > 1 }; };
template struct Lam<int>;

template <class T> struct Scoped { enum class M { X = T(2) + 1, Y = X * 2.0 > 1 }; };
int scoped = (int)Scoped<int>::M::Y;
template <class T> int block() { enum M { X = T(2) + 1, Y = X * 2.0 > 1 }; return 0; }
template int block<int>();
