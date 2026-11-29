// Token-less selections for defaulted comparisons (spec/ast.md §18.15, WP-3706):
// member operator==, ADL operator== with associated set, using-directive
// operator==, built-in int/enum member comparisons, base class comparisons,
// defaulted operator<=>, and class template per-specialization rows.
//@ std: c++20
//@ written-refs: token-less-defaulted-cmp.refs
namespace std {
struct strong_ordering {
  int v;
  static const strong_ordering less;
  static const strong_ordering equal;
  static const strong_ordering greater;
  friend bool operator==(strong_ordering, int);
  friend bool operator!=(strong_ordering, int);
};
} // namespace std

namespace n {
struct Mem {
  bool operator==(const Mem &) const;
  std::strong_ordering operator<=>(const Mem &) const;
};
struct Adl {};
bool operator==(const Adl &, const Adl &);
enum E { e0 };
} // namespace n

namespace udir_cmp {
struct U {};
bool operator==(const U &, const U &);
} // namespace udir_cmp

struct Base {
  bool operator==(const Base &) const;
};

using namespace udir_cmp;
struct R : Base {
  n::Mem m;
  n::Adl a;
  udir_cmp::U u;
  int i;
  n::E e;
  bool operator==(const R &) const = default;
};

struct Sp {
  int x;
  n::Mem m;
  std::strong_ordering operator<=>(const Sp &) const = default;
};

template <class T> struct Box {
  T val;
  bool operator==(const Box &) const = default;
};

void use_dep(Box<n::Mem> a, Box<n::Adl> b, Box<int> c) {
  (void)(a == a);
  (void)(b == b);
  (void)(c == c);
}
