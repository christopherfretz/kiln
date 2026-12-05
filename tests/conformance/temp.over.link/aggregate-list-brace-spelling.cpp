// WP-4564: [temp.over.link]/5 keeps the written braces in a dependent
// expression profile even when initialization builds the same subobjects.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags

struct Pair { int x; int y; };
struct Wrap { Pair p; int z; };

template<class T> auto make(T) -> decltype(Wrap{1, 2, 3}, T{}) { return {}; }
template<class T> auto make(T) -> decltype(Wrap{{1, 2}, 3}, T{}) { return {}; }

template<class T> constexpr int sum(T value) {
  Wrap flat{value, 2, 3};
  Wrap nested{{value, 2}, 3};
  return flat.p.x + flat.p.y + flat.z + nested.p.x + nested.p.y + nested.z;
}
static_assert(sum(1) == 12);
