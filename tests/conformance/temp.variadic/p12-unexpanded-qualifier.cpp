// [temp.variadic]/12: a pack named only in the qualifier or in the explicit
// template arguments of a name is an unexpanded pack, and the diagnostic
// names it; in a lambda-expression's body also the lambda's own. A default
// member initializer is checked like another initializer.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 28:30 error "initializer contains unexpanded parameter pack 'Ts'"
//@ diag: 30:29 error "initializer contains unexpanded parameter pack 'Ts'"
//@ diag: 32:38 error "initializer contains unexpanded parameter pack 'Ts'"
//@ diag: 34:25 error "initializer contains unexpanded parameter pack 'Ts'"
//@ diag: 35:48 error "expression contains unexpanded parameter pack 'Ts'"
//@ diag: 36:54 error "default argument contains unexpanded parameter pack 'Ts'"
//@ diag: 37:64 error "expression contains unexpanded parameter pack 'Ts'"
//@ diag: 39:11 error "initializer contains unexpanded parameter pack 'Ts'"
//@ diag: 40:11 error "initializer contains unexpanded parameter pack 'Ts'"
//@ diag: 41:8 error "initializer contains unexpanded parameter pack 'Ts'"
//@ diag: 42:15 error "initializer contains unexpanded parameter pack 'Ts'"
//@ diag: 45:44 error "expression contains unexpanded parameter pack 'Us'"
//@ diag: 46:60 error "expression contains unexpanded parameter packs 'Us' and 'u'"
//@ diag: 48:44 error "expression contains unexpanded parameter pack 'Us'"
//@ diag: 51:12 error "initializer contains unexpanded parameter pack 'Ts'"
//@ diag: 53:49 error "expression contains unexpanded parameter pack 'Ts'"
//@ diag: 54:58 error "expression contains unexpanded parameter pack 'Ts'"
template <class...> struct L {
  static constexpr int n = 7;
};
template <class... Ts>
constexpr int by_qualifier = Ts::nope;
template <class... Ts>
constexpr int by_argument = L<Ts>::n;
template <class T, class... Ts>
constexpr int by_explicit_argument = T::template m<Ts>();
template <class T, class... Ts>
constexpr int by_both = T::template m<Ts>(L<Ts>::n);
template <class... Ts> int returned() { return L<Ts>::n; }
template <class... Ts> void default_argument(int i = Ts::nope);
template <class... Ts> void exception_specification() noexcept(Ts::nope);
template <class... Ts> struct A {
  int e = Ts::nope;
  int f = sizeof(Ts);
  int g{L<Ts>::n};
  int h : 3 = Ts::nope;
  int ok = (Ts::n + ... + 0);
};
auto own = []<class... Us>(Us...) { return Us::nope; };
auto own_and_parameter = []<class... Us>(Us... u) { return L<Us>::n + u; };
template <class... Ts> void in_a_function() {
  auto l = []<class... Us>(Us...) { return Us::nope; };
}
template <class... Ts> void outer_pack() {
  auto l = [] { return Ts::nope; };
}
template <class... Ts> void destroyed(int *p) { p->~Ts(); }
template <class... Ts> void destroyed_in_scope(int *p) { p->Ts::~Ts(); }
