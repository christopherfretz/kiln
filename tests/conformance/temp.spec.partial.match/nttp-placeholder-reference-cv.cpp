// WP-4608, [temp.deduct.type]/20. A placeholder must reproduce the
// corresponding fixed parameter type in class and variable partial
// matching and deduction from a function parameter.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
//@ skip(gcc): GCC 16.1 matches the const reference against a mutable reference parameter

template<int &> struct Ref;
template<const int &> struct ConstRef;
template<class> struct Match { static constexpr int value = 0; };
template<const auto &x> struct Match<Ref<x>> { static constexpr int value = 1; };
template<const auto &x> struct Match<ConstRef<x>> {
  static constexpr int value = __is_same(decltype(x), const int &);
};

template<class> constexpr bool variable_match = false;
template<const auto &x> constexpr bool variable_match<Ref<x>> = true;
template<const auto &x> constexpr bool variable_match<ConstRef<x>> = true;

template<const auto &x> char select(Ref<x> *);
template<const auto &x> char select(ConstRef<x> *);
long select(...);

int value;
static_assert(Match<Ref<value>>::value == 0);
static_assert(Match<ConstRef<value>>::value == 1);
static_assert(!variable_match<Ref<value>> && variable_match<ConstRef<value>>);
static_assert(__is_same(decltype(select((Ref<value> *)nullptr)), long));
static_assert(__is_same(decltype(select((ConstRef<value> *)nullptr)), char));

template<const auto &x> struct Direct {
  static constexpr bool matches = __is_same(decltype(x), const int &);
};
static_assert(Direct<value>::matches);
