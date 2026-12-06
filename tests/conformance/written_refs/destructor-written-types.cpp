// Explicit destructor calls record their written destructor type name with
// resolved type, alias/typedef entity, using-shadow `found`, and lookup routes
// in the same form as other written type names (spec/ast.md §5.11, §18.4,
// WP-4668). With -DPROOF=1, flipping the alias/typedef or lookup route flips
// compilation (destructor-written-types-proof.cpp).
//@ std: c++20
//@ written-refs: destructor-written-types.refs

#ifndef PROOF
#define PROOF 0
#endif

struct Other {
  ~Other() {}
};

struct Impl {
  using self_type = Impl;
  ~Impl() {}
};

template <typename T>
struct Expected {
#if PROOF
  using error_type = Other;
#else
  using error_type = Impl;
#endif
  Impl *get();
  ~Expected() { get()->~error_type(); }
};

namespace detail {
struct Box {
  ~Box() {}
};
#if PROOF
using BoxAlias = Other;
using ShadowAlias = Other;
using IntAlias = double;
#else
using BoxAlias = Box;
using ShadowAlias = Box;
using IntAlias = int;
#endif
template <typename T>
struct Wrap {
  ~Wrap() {}
};
#if PROOF
template <typename T>
using WrapAlias = Other;
#else
template <typename T>
using WrapAlias = Wrap<T>;
#endif
} // namespace detail

using detail::IntAlias;
using detail::ShadowAlias;

namespace qual_ns {
struct Node {
  ~Node() {}
};
#if PROOF
using NodeAlias = Other;
#else
using NodeAlias = Node;
#endif
} // namespace qual_ns

struct HasMemberAlias {
  using error_type = HasMemberAlias;
  ~HasMemberAlias() {}
};

template <typename T>
void destroy_dep_member(T *p) {
  p->~error_type();
}

template <typename T>
void destroy_dep_param(T *p) {
  p->~T();
}

void use_all(Impl *ip, detail::Box *bp, detail::Wrap<int> *wp,
             qual_ns::Node *np, int *xp, HasMemberAlias *hp) {
  using namespace detail;
  Impl iv;
  int xv = 0;
  ip->~Impl();
  ip->~self_type();
  bp->~BoxAlias();
  bp->~ShadowAlias();
  wp->~WrapAlias<int>();
  np->qual_ns::Node::~Node();
  np->qual_ns::Node::~NodeAlias();
  iv.~decltype (iv)();
  xv.~decltype (xv)();
  xp->~IntAlias();
  xp->detail::IntAlias::~IntAlias();
  destroy_dep_member(hp);
  destroy_dep_param(ip);
  destroy_dep_param(xp);
}

void use_shadows(detail::Box *bp, int *xp) {
  bp->~ShadowAlias();
  xp->~IntAlias();
}

void force_expected(Expected<int> *e) { e->~Expected(); }
