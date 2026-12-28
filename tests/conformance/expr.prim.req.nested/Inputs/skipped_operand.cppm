export module skipped_operand;
export struct X {};
export template <class T> struct Tag { friend constexpr auto probe(Tag); };
export template <class T> struct Inj { friend constexpr auto probe(Tag<T>) { return 1; } };
export template <class T> struct Bad { static_assert(sizeof(T) == 0, "instantiated"); };
export template <class T> concept Has = requires { probe(Tag<T>{}); };
export template <class T> concept A = requires { typename T::a; };
export template <class T> concept C = requires { requires A<T> && (sizeof(Inj<T>) > 0); };
export template <class T> concept D = requires(T t) { requires !A<decltype(t)> || (sizeof(Bad<T>) > 0); };
export template <class T> constexpr int f() {
  if constexpr (requires { requires A<T> && (sizeof(Bad<T>) > 0); }) return 50; else return 7;
}
