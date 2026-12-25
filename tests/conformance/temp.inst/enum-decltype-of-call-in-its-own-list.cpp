// [dcl.type.decltype]/2, [expr.call]: a call that returns the enumeration by
// value is valid as the operand of `decltype`, also as the right operand of a
// comma there: no temporary is made, so its type may be incomplete. The
// enumeration is incomplete in its own list. kiln follows the text and answers 7;
// clang 19 and 22 answer 2 to each of the first five, GCC 16.1 answers 7, but 2
// for the comma. Before WP-5944 kiln answered 2 for a member or local class,
// because it did not find `M`, and 7 at block scope. In every other place
// the call needs a complete type and is refused, as in clang and GCC.
//@ std: c++20
//@ skip(clang): clang refuses the call as the operand of `decltype`
//@ skip(gcc): GCC 16.1 refuses the call as the right operand of a comma there
//@ expect: compile-ok
struct H { template <class T> T ret(); };
template <class T> T make();

#define LIST                                                                   \
  Pointer = requires(M (*g)()) { sizeof(decltype(g()) *); } ? 7 : 2,           \
  Template = requires { sizeof(decltype(make<M>()) *); } ? 7 : 2,              \
  Member = requires(H &h) { sizeof(decltype(h.template ret<M>()) *); } ? 7 : 2, \
  Paren = requires(M (*g)()) { sizeof(decltype((g())) *); } ? 7 : 2,           \
  Right = requires(M (*g)()) { sizeof(decltype(0, g()) *); } ? 7 : 2,          \
  Left = requires(M (*g)()) { sizeof(decltype(g(), 0) *); } ? 7 : 2,           \
  Size = requires(M (*g)()) { sizeof(g()); } ? 7 : 2,                          \
  Noexcept = requires(M (*g)()) { noexcept(g()); } ? 7 : 2,                    \
  Call = requires(M (*g)()) { g(); } ? 7 : 2
#define CHECK(E)                                                               \
  E::Pointer == 7 && E::Template == 7 && E::Member == 7 && E::Paren == 7 &&    \
      E::Right == 7 && E::Left == 2 && E::Size == 2 && E::Noexcept == 2 &&     \
      E::Call == 2

template <class T> struct Class { enum M { LIST }; };
template <class T> struct Outer { struct In { enum M { LIST }; }; };
template <class T> struct Partial;
template <class T> struct Partial<T *> { enum M { LIST }; };
template <class T> struct Packed { enum __attribute__((packed)) M { LIST }; };
template <class T> constexpr bool block() {
  enum M { LIST };
  return CHECK(M);
}
template <class T> constexpr bool local() {
  struct L { enum M { LIST }; };
  return CHECK(L);
}
static_assert(CHECK(Class<int>) && CHECK(Outer<int>::In) && CHECK(Partial<int *>));
static_assert(CHECK(Packed<int>) && block<int>() && local<int>());
