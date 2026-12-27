// [expr.static.cast]/4, [dcl.enum]/6: in the enumerator list of an
// instantiated enumeration without a fixed underlying type, a cast to it of an
// operand that has this type already converts nothing and is valid, as in
// clang; `M{r}` makes an object of the incomplete type and is not. Not for GCC,
// which refuses each of the casts. A lambda's deduced result and a statement
// expression may be of the type too. WP-5944.
//@ std: c++23
//@ expect: run
//@ skip(gcc): refuses a cast to the incomplete type also for an operand of it
extern "C" int printf(const char *, ...);

// A valid cast in a lambda's body, which is no immediate context.
template <class T> int body() {
  enum M { X = 1, Y = [](M *p) { if (p) (void)static_cast<M>(*p); return 5; }(nullptr) };
  return Y;
}
template <class T> constexpr int result() {
  enum M {
    X = 1,
    Copy = requires { [](M &r) { return r; }; } ? 7 : 2,
    Cast = requires { [](M &r) { return static_cast<M>(r); }; } ? 7 : 2,
    Statement = requires { [](M &r) { return ({ r; }); }; } ? 7 : 2,
    Written = requires { [](M &r) -> M { return r; }; } ? 7 : 2
  };
  return Copy * 1000 + Cast * 100 + Statement * 10 + Written;
}
static_assert(result<int>() == 7772);
template <class T> constexpr int paren() {
  enum M { X = 1, Y = requires(M &r) { M(r); } ? 7 : 2 };
  return Y;
}
static_assert(paren<int>() == 7);

#define LIST                                                                   \
  Fn = requires(M &r) { M(r); } ? 7 : 2,                                       \
  Style = requires(const M &r) { (M)r; } ? 7 : 2,                              \
  Static = requires(M *p) { static_cast<M>(*p); } ? 7 : 2,                     \
  Const = requires(M &r) { static_cast<const M>(r); } ? 7 : 2,                 \
  Volatile = requires(volatile M &r) { static_cast<M>(r); } ? 7 : 2,           \
  Auto = requires(M &r) { auto(r); } ? 7 : 2,                                  \
  Cond = requires(M &r) { true ? r : static_cast<M>(r); } ? 7 : 2,             \
  Brace = requires(M &r) { M{r}; } ? 7 : 2,                                    \
  AutoBrace = requires(M &r) { auto{r}; } ? 7 : 2,                             \
  Other = requires(O &o) { static_cast<M>(o); } ? 7 : 2
#define CHECK(E)                                                               \
  E::Fn == 7 && E::Style == 7 && E::Static == 7 && E::Const == 7 &&            \
      E::Volatile == 7 && E::Auto == 7 && E::Cond == 7 && E::Brace == 2 &&     \
      E::AutoBrace == 2 && E::Other == 2

enum O { OA };
template <class T> struct Member { enum M { LIST }; };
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
static_assert(CHECK(Member<int>) && CHECK(Outer<int>::In) && CHECK(Partial<int *>));
static_assert(CHECK(Packed<int>) && block<int>() && local<int>());

int main() { printf("%d\n", body<int>()); return body<int>() - 5; }
