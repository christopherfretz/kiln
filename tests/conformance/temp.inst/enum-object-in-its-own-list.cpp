// [dcl.enum]/6, [temp.deduct]/8: in the enumerator list of an instantiated
// enumeration without a fixed underlying type the enumeration is incomplete:
// no assignment to it, no parameter or result of it, no `!`, no
// `reinterpret_cast`, no cast of it to another enumeration, no index of it, no
// pseudo-destructor. Each is a substitution failure, as in clang. The uses that
// kiln still accepts are in enum-incomplete-uses-accepted-in-its-own-list.cpp
// (WP-6355).
// Reading it as an integer or a `bool` is valid. WP-5944.
//@ std: c++20
//@ expect: compile-ok
//@ skip(gcc): GCC 14 crashes on the list
enum O { OA };
typedef int Vec __attribute__((vector_size(16)));
template <class M> struct V { V(M); };
template <class M> struct Mem { void by_value(M); void by_ref(const M &); };
template <class M> void take(M);
template <class M> struct Pick { static char f(M); static int f(...); static int g(M); static int g(...); };
template <class T> concept Assignable = requires(T &a) { a = a; };
void take_int(int);

#define LIST                                                                   \
  Assign = requires(M *p) { *p = *p; } ? 7 : 2,                                \
  AssignRef = requires(M &r, const M &c) { r = c; } ? 7 : 2,                   \
  AssignVol = requires(volatile M &r) { r = r; } ? 7 : 2,                      \
  AssignNoexcept = requires(M &r) { noexcept(r = r); } ? 7 : 2,                \
  AssignConcept = Assignable<M> ? 7 : 2,                                       \
  Pointer = requires(M &r, void (*f)(M)) { f(r); } ? 7 : 2,                    \
  Member = requires(M &r, Mem<M> &m) { m.by_value(r); } ? 7 : 2,               \
  Deduced = requires(M &r) { take(r); } ? 7 : 2,                               \
  Overload = requires(M &r) { Pick<M>::f(r); } ? 7 : 2,                        \
  Ctor = requires(M &r) { V<M>(r); } ? 7 : 2,                                  \
  Reinterpret = requires(M &r) { reinterpret_cast<M>(r); } ? 7 : 2,            \
  ToPointer = requires(M &r) { reinterpret_cast<int *>(r); } ? 7 : 2,          \
  ToEnum = requires(M &r) { static_cast<O>(r); } ? 7 : 2,                      \
  Not = requires(M &r) { !r; } ? 7 : 2,                                        \
  Real = requires(M &r) { __real__ r; } ? 7 : 2,                               \
  Result = requires { []() -> M { throw 1; }; } ? 7 : 2,                       \
  Index = requires(M &r, int *p) { p[r]; } ? 7 : 2,                            \
  VecIndex = requires(M &r, Vec &v) { v[r]; } ? 7 : 2,                         \
  Add = requires(M &r, int *p) { p + r; } ? 7 : 2,                             \
  AddTo = requires(M &r, int *p) { p -= r; } ? 7 : 2,                          \
  Destroy = requires(M &r) { r.~M(); } ? 7 : 2,                                \
  Reads = requires(M &r, int &i, Mem<M> &m) {                                  \
    i = r; r ? 1 : 2; r && true; take_int(r); static_cast<int>(r); bool(r);    \
    m.by_ref(r); new int[r]; r == r; &r;                                       \
  } ? 7 : 2
#define CHECK(E)                                                               \
  E::Assign == 2 && E::AssignRef == 2 && E::AssignVol == 2 &&                  \
      E::AssignNoexcept == 2 && E::AssignConcept == 2 && E::Pointer == 2 &&    \
      E::Member == 2 && E::Deduced == 2 && E::Overload == 2 && E::Ctor == 2 && \
      E::Reinterpret == 2 && E::ToPointer == 2 && E::ToEnum == 2 &&            \
      E::Not == 2 && E::Real == 2 && E::Result == 2 &&                         \
      E::Index == 2 && E::VecIndex == 2 && E::Add == 2 && E::AddTo == 2 &&     \
      E::Destroy == 2 && E::Reads == 7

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

// A variable initialized with parentheses.
template <class T> constexpr int block_direct() {
  enum M { X = 1, Y = requires { ({ M m(*static_cast<M *>(nullptr)); 1; }); } ? 7 : 2 };
  return Y;
}
template <class T> constexpr int local_direct() {
  struct L { enum M { X = 1, Y = requires { ({ M m(*static_cast<M *>(nullptr)); 1; }); } ? 7 : 2 }; };
  return L::Y;
}
static_assert(block_direct<int>() == 2 && local_direct<int>() == 2);
