// Macro-heavy templates: names and template-ids spelled by macros
// (WP-5452 digest input).
#define CAT_(a, b) a##b
#define CAT(a, b) CAT_(a, b)
#define TRAIT(name, expr) \
  template <class T, class = void> struct name { static constexpr bool value = false; }; \
  template <class T> struct name<T, decltype((void)(expr))> { static constexpr bool value = true; };
#define DECLVAL(T) (*static_cast<T*>(nullptr))
#define MEMBER(T, m) typename T::m
#define MAKE_GETTER(n) \
  template <class T> auto CAT(get_, n)(const T& t) -> decltype(t.n) { return t.n; }

TRAIT(has_size, DECLVAL(T).size())
TRAIT(has_begin, DECLVAL(T).begin())
MAKE_GETTER(first)
MAKE_GETTER(second)

namespace m {
struct V { using value_type = int; int first = 1; long second = 2; int size() const { return 0; } };
template <class T> using value_t = MEMBER(T, value_type);
template <class T, class U = value_t<T>> U front(const T& t) { return U(t.size()); }
}

int CAT(fn, 1)() {
  m::V v;
  static_assert(has_size<m::V>::value && !has_begin<m::V>::value);
  return get_first(v) + static_cast<int>(get_second(v)) + m::front(v);
}
