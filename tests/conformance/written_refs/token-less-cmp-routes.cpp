// The routes of a defaulted comparison's subobject comparisons (spec/ast.md
// §18.16.4, WP-3957): its operator lookups are the ones of its definition
// context ([class.compare.default]/1, [over.match.oper]/3.2), so the
// routes are those of that walk, complete where an operator expression
// written there would get complete routes: through a using-declaration,
// through a direct using-directive, for the implicit `==` of a defaulted
// `<=>`, for a secondary comparison ([class.compare.secondary]) and for
// a class template's specializations, and through a transitive
// using-directive chain (`udir=hop>ext`, WP-3961), in a class and in a
// class template.
//@ std: c++20
//@ written-refs: token-less-cmp-routes.refs
namespace std {
struct strong_ordering {
  int v;
  static const strong_ordering less, equal, greater;
  friend constexpr bool operator==(strong_ordering, int) { return true; }
  friend constexpr bool operator!=(strong_ordering, int) { return true; }
  friend constexpr bool operator<(strong_ordering, int) { return true; }
};
} // namespace std

namespace ext {
struct V {
  int x;
};
bool operator==(const V &, const V &);
std::strong_ordering operator<=>(const V &, const V &);
struct W {
  int x;
};
std::strong_ordering operator<=>(const W &, const W &);
} // namespace ext

// Through using-declarations: `==`, and `<=>` with its implicit `==`. A
// secondary `<` is rewritten to a `<=>` found by argument-dependent lookup
// only (one ordinary lookup finds is the best non-rewritten match, which
// deletes it, [class.compare.secondary]/2).
namespace legacy {
using ext::operator==;
using ext::operator<=>;
struct Eq {
  ext::V v;
  bool operator==(const Eq &) const = default;
};
struct Sp {
  ext::V v;
  std::strong_ordering operator<=>(const Sp &) const = default;
};
struct Lt {
  ext::W w;
  bool operator<(const Lt &) const = default;
  friend std::strong_ordering operator<=>(const Lt &, const Lt &);
};
} // namespace legacy

// Through a direct using-directive.
namespace direct {
using namespace ext;
struct Eq {
  ext::V v;
  bool operator==(const Eq &) const = default;
};
} // namespace direct

// A class template: per-specialization rows, complete.
namespace tmpl {
using ext::operator==;
template <class T> struct Box {
  T t;
  bool operator==(const Box &) const = default;
};
} // namespace tmpl

// A transitive using-directive chain: complete (`udir=hop>ext`).
namespace hop {
using namespace ext;
}
namespace chain {
using namespace hop;
struct Eq {
  ext::V v;
  bool operator==(const Eq &) const = default;
};
template <class T> struct Box {
  T t;
  bool operator==(const Box &) const = default;
};
} // namespace chain

bool use(tmpl::Box<ext::V> a, chain::Box<ext::V> b) { return a == a && b == b; }
