// [temp.expl.spec], [temp.spec.partial.general], GNU attributes: the
// declarations of a partial or explicit specialization of a class template
// are not compared with each other, and a use of a variable template sees
// the attributes of its first declaration: no diagnostic for any of these.
// spec/sema-templates.md "Attributes of a specialization" (WP-5800).
//@ expect: compile-ok
//@ std: c++20
//@ args: -Werror
#define ATTR(...) __attribute__((__VA_ARGS__))
template <class T> struct U {};

// After the definition.
template <> struct U<int> { char c; int i; };
template <> struct ATTR(packed) U<int>;
template <> struct ATTR(aligned(64)) U<int>;
template <> struct ATTR(ms_struct) U<int>;
template <> struct ATTR(visibility("hidden")) U<int>;
template <> struct [[nodiscard]] U<int>;
template <class T> struct U<T *> { char c; int i; };
template <class T> struct ATTR(packed) U<T *>;
template <class T> struct ATTR(aligned(64)) U<T *>;
template <class T> struct ATTR(ms_struct) U<T *>;
template <class T> struct ATTR(visibility("hidden")) U<T *>;
static_assert(sizeof(U<int>) == 8 && sizeof(U<int *>) == 8);

// Before it.
template <> struct ATTR(visibility("hidden")) U<short>;
template <> struct ATTR(visibility("default")) U<short> { char c; };
template <> struct ATTR(aligned(64)) U<long>;
template <> struct U<long> { char c; };
template <> struct alignas(64) U<char>;
template <> struct alignas(8) U<char> { char c; };
template <class T> struct alignas(64) U<T &>;
template <class T> struct U<T &> { char c; };
static_assert(sizeof(U<long>) == 1 && sizeof(U<char>) == 8 && sizeof(U<int &>) == 1);
template <> struct [[deprecated]] U<bool>;
template <> struct U<bool> { int i; };
U<bool> *u;

// The first declaration of a variable template alone.
template <class T> extern int later;
template <class T> [[deprecated]] extern int later;
template <class T> ATTR(unavailable) int later = 1;
int l = later<int>;
struct S { template <class T> static int member; };
template <class T> [[deprecated]] int S::member = 1;
int m = S::member<int>;

// `unused` and `maybe_unused` are one attribute, for an ordinary class too:
// after the definition the other spelling adds nothing.
struct [[maybe_unused]] V {};
struct ATTR(unused) V;
struct ATTR(unused) W {};
struct [[maybe_unused]] W;
