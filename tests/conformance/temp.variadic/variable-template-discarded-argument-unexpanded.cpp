// [temp.variadic]/12 (WP-5256). The written argument must expand its pack
// even when the variable template's canonical argument has discarded it.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:10 error "expression contains unexpanded parameter pack 'Us'"
//@ diag: 19:5 error "declaration type contains unexpanded parameter pack 'Ts'"

template <class> using Discard = int;
template <class...> using void_t = void;
template <class> constexpr bool value = true;
template <bool> struct Select {};

template <class... Us> bool expression() {
  return value<Discard<Us>>;
}

template <class... Ts>
int declaration(Select<value<void_t<typename Ts::member>>>* = nullptr) {
  return 1;
}
