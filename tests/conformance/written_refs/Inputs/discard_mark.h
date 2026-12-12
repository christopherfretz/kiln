// The traits the discard-mark-* tests share (spec/ast.md §18.14.14).
namespace dm {
template <class T> T &&declval() noexcept;
template <class T, T v> struct integral_constant { static constexpr T value = v; };
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class F, class T>
struct is_convertible : integral_constant<bool, __is_convertible(F, T)> {};
template <class C> using result_t = decltype(declval<C &>()());
struct Str { Str(const char *); };
struct Meta { int x; };
} // namespace dm
