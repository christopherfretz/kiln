// [over.match.viable]/3: the requires-clause of a lambda called in a partial
// specialization's constraint, an alias template's constraint, a default
// template argument or a decltype in a signature decides whether the call is
// valid there ([temp.spec.partial.match]/2, [temp.names]/9,
// [temp.deduct.general]/8).
//@ std: c++20
//@ oracle: gcc
//@ skip(clang): clang 22 does not check the clause; clang 19 has an error or crashes
struct S { static constexpr bool v = true; };
struct N { static constexpr bool v = false; };
template <class T> concept V = T::v;
struct Yes { char x[4]; };
struct No { char x[9]; };
#define TRAILING [](T *) requires (T::v) { return 1; }((T *)nullptr) == 1
#define GENERIC [](auto) requires (T::v) { return 1; }(0) == 1
#define HEAD []<class U> requires (U::v) (U *) { return 1; }((T *)nullptr) == 1
#define PLACEHOLDER [](V auto) { return 1; }(T{}) == 1
#define CHOICE(f)                                                              \
  static_assert(sizeof(f((S *)nullptr)) == 4);                                 \
  static_assert(sizeof(f((N *)nullptr)) == 9)
#define ROWS(id, ...)                                                          \
  template <class T> struct Class##id : No {};                                 \
  template <class T> requires (__VA_ARGS__) struct Class##id<T> : Yes {};      \
  static_assert(sizeof(Class##id<S>) == 4);                                    \
  static_assert(sizeof(Class##id<N>) == 9);                                    \
  template <class T> constexpr int variable##id = 9;                           \
  template <class T> requires (__VA_ARGS__) constexpr int variable##id<T> = 4; \
  static_assert(variable##id<S> == 4);                                         \
  static_assert(variable##id<N> == 9);                                         \
  template <class T> requires (__VA_ARGS__) using Alias##id = T;               \
  template <class T> Yes alias##id(Alias##id<T> *, T *);                       \
  template <class T> No alias##id(const void *, const T *);                    \
  static_assert(sizeof(alias##id((S *)nullptr, (S *)nullptr)) == 4);           \
  static_assert(sizeof(alias##id((N *)nullptr, (N *)nullptr)) == 9);           \
  template <class T, bool B = (__VA_ARGS__)> Yes value##id(T *);               \
  template <class T> No value##id(const T *);                                  \
  CHOICE(value##id);                                                           \
  template <class T, class B = decltype(__VA_ARGS__)> Yes type##id(T *);       \
  template <class T> No type##id(const T *);                                   \
  CHOICE(type##id);                                                            \
  template <class T> auto result##id(T *) -> decltype((__VA_ARGS__), Yes{});   \
  template <class T> No result##id(const T *);                                 \
  CHOICE(result##id);                                                          \
  template <class T> Yes parameter##id(T *, decltype(__VA_ARGS__) = true);     \
  template <class T> No parameter##id(const T *);                              \
  CHOICE(parameter##id)

ROWS(1, TRAILING);
ROWS(2, GENERIC);
ROWS(3, HEAD);
ROWS(4, PLACEHOLDER);

int main() {}
