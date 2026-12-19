// Dependent names, partial specializations, alias templates, default
// template arguments, constraints and deduction (WP-5452 digest input).
namespace n {
struct S { using type = int; static constexpr int value = 1; int f() const { return 0; } };
int g(S) { return 2; }
template <class T> struct Box { using type = typename T::type; T t; };
}

template <class T, class = void> struct has_type { static constexpr bool value = false; };
template <class...> using void_t = void;
template <class T> struct has_type<T, void_t<typename T::type>> { static constexpr bool value = true; };

template <class T> using inner_t = typename T::type;
template <class T, class U = inner_t<T>> struct Pair { T a; U b; };

template <class T> concept HasF = requires(const T& t) { t.f(); g(t); };
template <class T> concept Small = sizeof(T) <= 8 && HasF<T>;

template <HasF T> int call(const T& t) { return t.f() + g(t); }
template <class T> requires Small<T> int call2(T t) { return call(t); }

template <class T, inner_t<T> V = T::value> struct WithValue { static constexpr auto v = V; };

template <class T> struct Outer {
  template <class U> struct In { using type = typename T::type; U u; };
  template <class U> using alias = typename In<U>::type;
  alias<T> member{};
};

template <class T> auto deduce(T t) -> decltype(t.f()) { return t.f(); }
template <class T> auto deduce(T t, int = 0) -> decltype(g(t)) { return g(t); }

int use() {
  n::S s;
  Pair<n::S> p{};
  n::Box<n::S> b{};
  Outer<n::S> o;
  static_assert(has_type<n::S>::value && !has_type<int>::value);
  return call(s) + call2(s) + WithValue<n::S>::v + p.b + b.t.f() + o.member + deduce(s, 1);
}
