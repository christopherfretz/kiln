// WP-4608, [temp.deduct.type]/20. A placeholder pointer cannot add
// const to the pointee while matching the corresponding parameter.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags

template<int *> struct Ptr;
template<const int *> struct ConstPtr;
template<class> struct Match { static constexpr int value = 0; };
template<const auto *x> struct Match<Ptr<x>> { static constexpr int value = 1; };
template<const auto *x> struct Match<ConstPtr<x>> {
  static constexpr int value = __is_same(decltype(x), const int *);
};

template<const auto *x> char select(Ptr<x> *);
template<const auto *x> char select(ConstPtr<x> *);
long select(...);

int value;
static_assert(Match<Ptr<&value>>::value == 0);
static_assert(Match<ConstPtr<&value>>::value == 1);
static_assert(__is_same(decltype(select((Ptr<&value> *)nullptr)), long));
static_assert(__is_same(decltype(select((ConstPtr<&value> *)nullptr)), char));

template<const auto *x> struct Direct {
  static constexpr bool matches = __is_same(decltype(x), const int *);
};
static_assert(Direct<&value>::matches);
