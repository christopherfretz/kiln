// The holder of each token-less selection row (spec/ast.md §18.15.1,
// §18.3, WP-3957): `in=` names the declaration whose definition holds the
// implicit use, by the rule an expression written at the same place
// follows. A defaulted comparison's rows are held by the defaulted
// function (an out-of-class one by that definition, the implicit `==` of
// a defaulted `<=>` by that `==`); a structured binding's protocol
// lookups by its decomposition declaration ([dcl.struct.bind]/1), at
// namespace or block scope; a range-for's by the function, lambda or
// variable whose text holds the statement ([stmt.ranged]/1). A
// per-specialization row (`spec=` naming the specialization) is held by
// the pattern's holder, as the pattern's names there are: the pattern's
// decomposition, lambda call operator or local variable.
//@ std: c++20
//@ written-refs: token-less-holders.refs
namespace std {
using size_t = decltype(sizeof 0);
template <class T> struct tuple_size;
template <size_t I, class T> struct tuple_element;
struct strong_ordering {
  int v;
  static const strong_ordering less, equal, greater;
  friend constexpr bool operator==(strong_ordering, int) { return true; }
  friend constexpr bool operator!=(strong_ordering, int) { return true; }
};
} // namespace std

namespace n {
struct I {
  int p;
  bool operator!=(const I &) const;
  I &operator++();
  int operator*() const;
};
struct R {
  I b, e;
};
I begin(R &);
I end(R &);
struct P {
  int a;
  int b;
};
template <std::size_t N> int get(const P &p) { return N == 0 ? p.a : p.b; }
struct V {
  int x;
};
bool operator==(const V &, const V &);
std::strong_ordering operator<=>(const V &, const V &);
} // namespace n
template <> struct std::tuple_size<n::P> {
  static constexpr std::size_t value = 2;
};
template <std::size_t I> struct std::tuple_element<I, n::P> {
  using type = int;
};
struct Agg {
  int x, y;
};

// Defaulted `==`, defaulted `<=>` (and its implicit `==`), out-of-class.
struct Eq {
  n::V v;
  bool operator==(const Eq &) const = default;
};
struct Sp {
  n::V v;
  std::strong_ordering operator<=>(const Sp &) const = default;
};
struct Out {
  n::V v;
  bool operator==(const Out &) const;
};
bool Out::operator==(const Out &) const = default;

// Structured bindings at namespace scope: tuple-like (ADL get) and built-in.
auto [ga, gb] = n::P{1, 2};
auto [gx, gy] = Agg{1, 2};

// Range-for in a function, in a lambda, and a block-scope binding.
int in_function(n::R &r) {
  int s = 0;
  for (int x : r)
    s += x;
  auto l = [&] {
    int t = 0;
    for (int x : r)
      t += x;
    return t;
  };
  auto [p, q] = n::P{1, 2};
  return s + l() + p + q;
}

// A range-for in a namespace-scope variable's initializer (in a lambda).
int from_var = [] {
  n::R r;
  int s = 0;
  for (int x : r)
    s += x;
  return s;
}();

// A member function of a class template instantiated twice: the
// dependent range-for and binding are per specialization.
template <class T> struct Box {
  T t;
  int sum() {
    int s = 0;
    for (int x : t.r)
      s += x;
    auto [u, w] = t.p;
    return s + u + w;
  }
};
struct HasR1 {
  n::R r;
  n::P p;
};
struct HasR2 {
  n::R r;
  Agg p;
};
int twice() {
  Box<HasR1> a;
  Box<HasR2> b;
  return a.sum() + b.sum();
}

// In a function template: a range-for in a lambda, a conversion in a
// local variable's initializer and one in a lambda inside it.
struct Wide {
  operator long() const;
};
template <class T> int in_lambda(T &t) {
  return [&] {
    int s = 0;
    for (int x : t)
      s += x;
    return s;
  }();
}
template <class T> long local_init(T w) {
  long v = w;
  long l = [&] { long in = w; return in; }();
  return v + l;
}
int templ_uses() {
  n::R r;
  return in_lambda(r) + (int)local_init(Wide{});
}
