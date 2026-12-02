// The prefix of udir-paths-pch.cpp and udir-paths-pch-include.cpp: one
// `Ordinary` route per using-directive path (spec/ast.md §18.16.4,
// WP-3961, [namespace.udir]/2, [basic.lookup.unqual]/2-3).
namespace legacy {
struct S {
  int v;
};
constexpr int f(int x) { return x; }
constexpr bool operator!=(S a, S b) { return a.v != b.v; }
} // namespace legacy
// One of two directives: the including file writes the other.
using namespace legacy;

// A chain of two directives: `b` -> `c` -> `a`.
namespace ext {
enum E : unsigned { ex = 1, ey = 2 };
namespace ops {
constexpr E operator|(E, E) { return E(0); }
} // namespace ops
} // namespace ext
namespace ch {
namespace a {
using ::ext::ops::operator|;
}
namespace c {
using namespace a;
}
namespace b {
using namespace c;
struct H {
  int v = int(unsigned(ext::ex | ext::ey));
};
} // namespace b
} // namespace ch

// A chain of three directives: `w` -> `x` -> `y` -> `z`.
namespace h3 {
namespace z {
int g3(int);
}
namespace y {
using namespace z;
}
namespace x {
using namespace y;
}
namespace w {
using namespace x;
inline int call3() { return g3(3); }
} // namespace w
} // namespace h3

// A diamond: `top` reaches `base` through `l` and through `r`.
namespace dia {
namespace base {
int gd(int);
}
namespace l {
using namespace base;
}
namespace r {
using namespace base;
}
namespace top {
using namespace l;
using namespace r;
inline int calld() { return gd(1); }
} // namespace top
} // namespace dia

// A cycle: `p` <-> `q`; each namespace is visited once per path.
namespace cyc {
namespace p {
int gc(int);
}
namespace q {
using namespace p;
}
namespace p {
using namespace q;
}
inline int callp() {
  using namespace p;
  return gc(1);
}
inline int callq() {
  using namespace q;
  return gc(2);
}
} // namespace cyc

// The same namespace nominated from an enclosing namespace, an inline
// namespace and two nested blocks.
namespace mix {
namespace tgt {
int gm(int);
}
using namespace tgt;
inline namespace v2 {
using namespace tgt;
inline int callv() { return gm(1); }
} // namespace v2
inline int callm() {
  using namespace tgt;
  {
    using namespace tgt;
    return gm(2);
  }
}
} // namespace mix

// Dependent calls through a chain: the per-specialization rows.
namespace dep {
namespace impl {
struct W {};
template <class T> int gt(T);
} // namespace impl
namespace mid {
using namespace impl;
}
namespace use {
using namespace mid;
template <class T> int callt(T t) { return gt(t); }
template <class T> struct C {
  int run(T t) { return gt(t); }
};
} // namespace use
template <class T> int blkt(T t) {
  using namespace use;
  return gt(t);
}
} // namespace dep
