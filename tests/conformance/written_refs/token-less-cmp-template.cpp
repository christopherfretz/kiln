// The routes of the subobject comparisons of a defaulted comparison made
// by a template instantiation (spec/ast.md §18.16.4, WP-5557): the ones
// of the pattern's `= default`, complete, also where the operator is
// found only in the scopes of a function template's block, through a
// member template's own instantiation, and for a `<=>` and its implicit
// `==`. In a block the route is the one an operator expression written
// there gets.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: token-less-cmp-template.refs
namespace std {
struct strong_ordering {
  int v;
  static const strong_ordering less, equal, greater;
  friend constexpr bool operator==(strong_ordering, int) { return true; }
  friend constexpr bool operator!=(strong_ordering, int) { return true; }
  friend constexpr bool operator<(strong_ordering, int) { return true; }
};
inline constexpr strong_ordering strong_ordering::less{-1}, strong_ordering::equal{0},
    strong_ordering::greater{1};
} // namespace std

struct E { int v; };
struct F { int v; };
namespace n {
bool operator==(const E &, const E &);
std::strong_ordering operator<=>(const E &, const E &);

// Member and friend forms, and `<=>` with its implicit `==`.
template <class T> struct Member {
  T m;
  bool operator==(const Member &) const = default;
};
template <class T> struct Friend {
  T m;
  friend bool operator==(const Friend &, const Friend &) = default;
};
template <class T> struct Three {
  T m;
  std::strong_ordering operator<=>(const Three &) const = default;
};
// Two levels of instantiation.
template <class T> struct Outer {
  template <class U> struct Inner {
    T m;
    friend bool operator==(const Inner &, const Inner &) = default;
  };
};
} // namespace n

template <class T> bool using_declaration(T a) {
  using n::operator==;
  struct L {
    T m;
    bool operator==(const L &) const = default;
  };
  return L{a} == L{a};
}
template <class T> bool using_directive(T a) {
  using namespace n;
  struct L {
    T m;
    bool operator==(const L &) const = default;
  };
  return L{a} == L{a};
}
template <class T> bool block_function(T a) {
  bool operator==(const T &, const T &);
  struct L {
    T m;
    bool operator==(const L &) const = default;
  };
  return a == a && L{a} == L{a};
}
template <class T> bool block_function_nondependent(T a) {
  bool operator==(const E &, const E &);
  struct L {
    E m;
    bool operator==(const L &) const = default;
  };
  return L{} == L{};
}

bool use(n::Member<E> a, n::Friend<E> b, n::Three<E> c, n::Outer<E>::Inner<int> d) {
  return a == a && b == b && c == c && c < c && d == d &&
         using_declaration(E{}) && using_directive(E{}) && block_function(E{}) &&
         block_function(F{}) && block_function_nondependent(0);
}
