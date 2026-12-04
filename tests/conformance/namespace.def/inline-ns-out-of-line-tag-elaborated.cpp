// WP-4235: an elaborated-type-specifier inside an out-of-line class definition
// qualified via an outer namespace (`struct n::C`) introduces `Fresh` into the
// written outer namespace `n` (matching clang 19 and 22), so a subsequent
// `namespace n { struct Fresh { int a; }; }` completes that same class.
//@ expect: compile-ok
//@ std: c++20

namespace n {
inline namespace v1 {
struct C;
}
} // namespace n

struct n::C {
  struct Fresh *p;
};

namespace n {
struct Fresh {
  int a;
};
} // namespace n

int use_q12(n::C c) {
  n::Fresh x{42};
  return c.p->a + x.a;
}
