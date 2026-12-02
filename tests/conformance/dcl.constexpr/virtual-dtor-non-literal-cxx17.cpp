// [basic.types]/10 (C++17): a literal class must have a trivial destructor and
// no virtual base classes; a defaulted virtual destructor is non-trivial, so it
// does not make the class a literal type before C++20. WP-3948.
//@ expect: compile-ok
//@ std: c++17
//@ strict-diags
struct P {
  constexpr P() = default;
  virtual ~P() = default;
};
static_assert(!__is_literal_type(P));

struct V { int x; };
struct D : virtual V {};
struct C : D {};
static_assert(!__is_literal_type(D));
static_assert(!__is_literal_type(C));
