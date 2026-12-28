// The first use of `enable_if_t<true, int>` is an instantiation-dependent
// argument with a value, used by a call in an initializer (spec/ast.md
// §18.14, WP-5845). At clang compat 19 the pattern names the alias
// specialization of the value, so its `alias:` key has the pattern as a
// place, `written:template@17:20`, as the plain argument `true` of `g` has
// (21:20). The call at 19:10 is a place too: it substitutes the argument again.
//@ std: c++20
//@ requires: clang<22
//@ args: -fkiln-written-ref-keys
//@ written-refs: alias-inst-dependent-value-first-use-compat19.refs
template <class...> using void_t = void;
template <class T, class U> struct is_same { static constexpr bool value = false; };
template <class T> struct is_same<T, T> { static constexpr bool value = true; };
template <bool, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class Y, enable_if_t<is_same<void, void_t<typename Y::q>>::value, int> = 0> char f(Y);
struct A { using q = int; };
char x = f(A{});
template <bool B, class T = void> using enable_if_u = typename enable_if<B, T>::type;
template <class Y, enable_if_u<true, int> = 0> char g(Y);
char y = g(A{});
