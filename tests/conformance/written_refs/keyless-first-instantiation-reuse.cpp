// A keyless first instantiation (e.g. from `static_assert`, with no active
// recording key scope) captures its caller events just like a keyed first
// instantiation, so later failed deductions that reuse the class, variable
// template initializer, or nested wrapper produce the exact same delegations
// and keys as when no keyless instantiation preceded them (spec/ast.md
// §18.9.3, §18.14.12, WP-4999).
//@ std: c++17
//@ args: -fclang-compat=19 -fkiln-written-ref-keys
//@ written-refs: keyless-first-instantiation-reuse.refs

template<bool B, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<bool v> struct bool_c { static constexpr bool value = v; };
template<class B> auto and_fn(int) -> typename enable_if<B::value, bool_c<true>>::type;
template<class B> auto and_fn(...) -> bool_c<false>;
template<class B> struct and_ : decltype(and_fn<B>(0)) {};
template<class B> constexpr bool and_v = and_<B>::value;
template<class T> struct is_int : bool_c<false> {};
template<class B> struct wrap { static constexpr bool value = and_<B>::value; };

namespace cls {
struct opt {
  opt(const char *);
  template<class U> typename enable_if<and_<is_int<U>>::value, opt &>::type operator=(U &&);
};
static_assert(!and_<is_int<const char *&>>::value, "");
void a(opt &r, const char *v) { r = v; }
void b(opt &r, const char *v) { r = v; }
} // namespace cls

namespace var {
struct opt {
  opt(int *);
  template<class U> typename enable_if<and_v<is_int<U *>>, opt &>::type operator=(U *);
};
static_assert(!and_v<is_int<int *>>, "");
void a(opt &r, int *v) { r = v; }
void b(opt &r, int *v) { r = v; }
} // namespace var

namespace nested {
struct opt {
  opt(double *);
  template<class U> typename enable_if<wrap<is_int<U *>>::value, opt &>::type operator=(U *);
};
static_assert(!and_<is_int<double *>>::value, "");
static_assert(!wrap<is_int<double *>>::value, "");
void a(opt &r, double *v) { r = v; }
void b(opt &r, double *v) { r = v; }
} // namespace nested
