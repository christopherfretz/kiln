// [dcl.enum]/6, [temp.deduct]/8: every 7 in this file is WRONG, the right
// answer is 2 (WP-6355). The enumeration is incomplete in its own list, so each
// of these uses of an `M` is a substitution failure: a conversion to a complex
// type, an assignment to an atomic object, a shift of a vector by it, an `M`
// made from `{}` for a reference parameter, a `switch` on it, and a structured
// binding of an array of two. clang 19 and 22 answer 2 to each; so does GCC 16.1
// for the complex types and `{}`. kiln accepts them since WP-5944. Before, it answered 2 for a member or local class,
// because it did not find `M`, and 7 at block scope.
// The uses that kiln refuses are in enum-object-in-its-own-list.cpp.
//@ std: c++20
//@ skip(clang): clang refuses these uses of an incomplete enumeration (WP-6355)
//@ skip(gcc): GCC 16.1 fails in the vector shift and has no `_Atomic` in C++
//@ expect: compile-ok
typedef int V4 __attribute__((vector_size(16)));

#define LIST                                                                   \
  Cast = requires(M &r) { (__complex__ double)r; } ? 7 : 2,                    \
  Static = requires(M &r) { static_cast<__complex__ double>(r); } ? 7 : 2,     \
  Assign = requires(M &r, __complex__ double &c) { c = r; } ? 7 : 2,           \
  Arg = requires(M &r, void (*f)(__complex__ double)) { f(r); } ? 7 : 2,       \
  IntArg = requires(M &r, void (*f)(__complex__ int)) { f(r); } ? 7 : 2,       \
  New = requires(M &r) { new __complex__ double(r); } ? 7 : 2,                 \
  Atomic = requires(M &r, _Atomic(int) &a) { a = r; } ? 7 : 2,                 \
  Shl = requires(M &r, V4 &v) { v << r; } ? 7 : 2,                             \
  Shr = requires(M &r, V4 &v) { v >> r; } ? 7 : 2,                             \
  Empty = requires(void (*f)(const M &)) { f({}); } ? 7 : 2
#define CHECK(E)                                                               \
  E::Cast == 7 && E::Static == 7 && E::Assign == 7 && E::Arg == 7 &&           \
      E::IntArg == 7 && E::New == 7 && E::Atomic == 7 && E::Shl == 7 &&        \
      E::Shr == 7 && E::Empty == 7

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

// These need a statement expression, so a function around it. (In a generic
// lambda clang accepts any statement expression in a `requires`.)
template <class T> constexpr int block_switch() {
  enum M { X = 1, Y = requires(M &r) { ({ switch (r) { default:; } 1; }); } ? 7 : 2 };
  return Y;
}
template <class T> constexpr int local_switch() {
  struct L { enum M { X = 1, Y = requires(M &r) { ({ switch (r) { default:; } 1; }); } ? 7 : 2 }; };
  return L::Y;
}
static_assert(block_switch<int>() == 7 && local_switch<int>() == 7);
template <class T> constexpr int block_binding() {
  enum M { X = 1, Y = requires { ({ auto [a, b] = *static_cast<M (*)[2]>(nullptr); 1; }); } ? 7 : 2 };
  return Y;
}
template <class T> constexpr int local_binding() {
  struct L { enum M { X = 1, Y = requires { ({ auto [a, b] = *static_cast<M (*)[2]>(nullptr); 1; }); } ? 7 : 2 }; };
  return L::Y;
}
template <class T> constexpr int local_reference_binding() {
  struct L { enum M { X = 1, Y = requires { ({ auto &[a, b] = *static_cast<M (*)[2]>(nullptr); 1; }); } ? 7 : 2 }; };
  return L::Y;
}
static_assert(block_binding<int>() == 7 && local_binding<int>() == 7);
static_assert(local_reference_binding<int>() == 7);
