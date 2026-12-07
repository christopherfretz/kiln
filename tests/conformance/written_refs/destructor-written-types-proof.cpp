// The PROOF world of destructor-written-types.cpp: flipping the aliases and
// typedefs named in explicit destructor calls flips compilation in kiln
// (compat 19 and 22), clang++-19, and clang++-22 (WP-4668).
//@ std: c++20
//@ expect: compile-fail
//@ diag: 30:25 error "'Impl'"
//@ diag: 63:8 error "(aka 'Other') in object destruction expression does not match the type 'detail::Box' of the object being destroyed"
//@ diag: 64:8 error "(aka 'Other') in object destruction expression does not match the type 'detail::Box' of the object being destroyed"
//@ diag: 65:7 error "no member named '~Other' in 'detail::Wrap<int>'"
//@ diag: 67:22 error "no member named '~Other' in 'qual_ns::Node'"
//@ diag: 68:8 error "the type of object expression ('int') does not match the type being destroyed ('IntAlias' (aka 'double')) in pseudo-destructor expression"
//@ diag: 69:26 error "the type of object expression ('int') does not match the type being destroyed"
//@ diag: 69:15 error "the type of object expression ('int') does not match the type being destroyed"
//@ diag: 73:8 error "(aka 'Other') in object destruction expression does not match the type 'detail::Box' of the object being destroyed"
//@ diag: 74:8 error "the type of object expression ('int') does not match the type being destroyed ('IntAlias' (aka 'double')) in pseudo-destructor expression"

struct Other {
  ~Other() {}
};

struct Impl {
  using self_type = Impl;
  ~Impl() {}
};

template <typename T>
struct Expected {
  using error_type = Other;
  Impl *get();
  ~Expected() { get()->~error_type(); }
};

namespace detail {
struct Box {
  ~Box() {}
};
using BoxAlias = Other;
using ShadowAlias = Other;
using IntAlias = double;
template <typename T>
struct Wrap {
  ~Wrap() {}
};
template <typename T>
using WrapAlias = Other;
} // namespace detail

using detail::IntAlias;
using detail::ShadowAlias;

namespace qual_ns {
struct Node {
  ~Node() {}
};
using NodeAlias = Other;
} // namespace qual_ns

void use_all(Impl *ip, detail::Box *bp, detail::Wrap<int> *wp,
             qual_ns::Node *np, int *xp) {
  using namespace detail;
  ip->~Impl();
  ip->~self_type();
  bp->~BoxAlias();
  bp->~ShadowAlias();
  wp->~WrapAlias<int>();
  np->qual_ns::Node::~Node();
  np->qual_ns::Node::~NodeAlias();
  xp->~IntAlias();
  xp->detail::IntAlias::~IntAlias();
}

void use_shadows(detail::Box *bp, int *xp) {
  bp->~ShadowAlias();
  xp->~IntAlias();
}

void force_expected(Expected<int> *e) { e->~Expected(); }
