// [expr.prim.req.nested]/1, [temp.constr.op]/2, /3: in a member alias template
// of an instantiated class an operand is substituted before it is known
// whether it is reached only when that instantiates nothing (WP-6495).
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 and 22 substitute the operand behind a dependent one
struct X {};
template <bool V> struct B { static constexpr bool v = V; };
template <class T> struct Bad { static_assert(sizeof(T) == 99, "instantiated"); static constexpr bool value = true; };
template <class T> constexpr bool body() { static_assert(sizeof(T) == 99, "instantiated"); return true; }
template <class T> constexpr auto deduced() { static_assert(sizeof(T) == 99, "instantiated"); return true; }
template <class T> consteval bool immediate() { static_assert(sizeof(T) == 99, "instantiated"); return true; }
template <class T> constexpr typename Bad<T>::type result() { return {}; }
template <class T> constexpr bool noex() noexcept(Bad<T>::value) { return true; }
template <class T> constexpr bool param(int = sizeof(Bad<T>)) { return true; }
template <class T, class V = typename Bad<T>::type> constexpr bool targ() { return true; }
template <class T> requires (Bad<T>::value) constexpr bool constrained() { return true; }
template <class T> constexpr bool over() { return true; }
template <class T, class V = typename Bad<T>::type> constexpr bool over() { return true; }
template <class T> constexpr bool var = Bad<T>::value;
template <class T> concept Con = Bad<T>::value;
#define ALIASES(name, op) \
  template <class U> using And_##name = B<requires { requires sizeof(U) == 4 && op; }>; \
  template <class U> using Or_##name = B<requires { requires sizeof(U) == 1 || op; }>
template <class T> struct M {
  ALIASES(body, body<T>());
  ALIASES(size, (sizeof(Bad<T>) > 0));
  ALIASES(deduced, deduced<T>());
  ALIASES(immediate, immediate<T>());
  ALIASES(result, result<T>());
  ALIASES(noex, noex<T>());
  ALIASES(param, param<T>());
  ALIASES(targ, targ<T>());
  ALIASES(constrained, constrained<T>());
  ALIASES(over, over<T>());
  ALIASES(var, var<T>);
  ALIASES(con, Con<T>);
  ALIASES(member, Bad<T>::value);
  ALIASES(nested, (sizeof(T) == 4 || body<T>()));
};
#define CHECK(name) static_assert(!M<X>::And_##name<char>::v && M<X>::Or_##name<char>::v)
CHECK(body);
CHECK(size);
CHECK(deduced);
CHECK(immediate);
CHECK(result);
CHECK(noex);
CHECK(param);
CHECK(targ);
CHECK(constrained);
CHECK(over);
CHECK(var);
CHECK(con);
CHECK(member);
CHECK(nested);
