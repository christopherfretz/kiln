// WP-4018: prototype `ParmVar`s of qualified friend declarations (spec/ast.md
// §18.3): when the qualifier names a namespace or class that does not enclose
// the befriending class, every prototype parameter is adopted by the friend
// declaration (or its befriended function declaration) rather than left owned
// by the qualifier scope. Covers all five shapes: function template
// specialization (empty and explicit args), non-template qualified friend,
// member / member-template-specialization friend, class template befriending
// (pattern and instantiation), and enclosing vs non-enclosing vs global
// qualifiers.
//@ written-refs: friend-qualified-param-owner.refs
//@ std: c++20

template <class U> constexpr int top_g(U u) { return u.p; }
namespace legacy {
struct C;
}
void top_f(legacy::C);

namespace acme {
template <class U> constexpr int g(U u) { return u.p; }
int f(legacy::C);
struct Other {
  int m(legacy::C);
  template <class U> int mt(U u) { return u.p; }
  template <class U> int mt2(U u) { return u.p; }
};
} // namespace acme

namespace legacy {
struct C {
  friend constexpr int ::acme::g<>(C);
  friend constexpr int ::acme::g<C>(C);
  friend int ::acme::f(C);
  friend int ::acme::Other::m(C);
  friend int ::acme::Other::mt<>(C);
  friend int ::acme::Other::mt2(C);
  friend constexpr int ::top_g<>(C);
  friend void ::top_f(C);
private:
  int p = 1;
};

template <class T> struct Box {
  friend constexpr int ::acme::g<>(Box);
  friend int ::acme::Other::mt<>(Box);
  friend int ::acme::Other::mt2(Box);
private:
  int p = 2;
};
} // namespace legacy

namespace outer {
template <class U> constexpr int og(U u) { return u.p; }
namespace inner {
struct E;
}
void of(inner::E);
namespace inner {
struct E {
  friend constexpr int ::outer::og<>(E);
  friend void ::outer::of(E);
private:
  int p = 3;
};
} // namespace inner
} // namespace outer

static_assert(::acme::g(legacy::C{}) == 1);
static_assert(::top_g(legacy::C{}) == 1);
static_assert(::acme::g(legacy::Box<int>{}) == 2);
static_assert(::outer::og(outer::inner::E{}) == 3);
