// Failed attempt unresolved rows record `found=` when lookup reached a
// declaration that could not be used ([temp.deduct.general]/8,
// [temp.res.general]/3, [temp.names]/5, [basic.lookup.qual]/1).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-attempt-unusable-found.refs

template<class...> using void_t = void;
template<class T> T &&declval();

struct X {
  int type;
  using not_tmpl = int;
  struct Nested {};
  enum Kind { K };
};

template<class T, class = void>
struct HasType { static constexpr bool value = false; };
template<class T>
struct HasType<T, void_t<typename T::type>> { static constexpr bool value = true; };

template<class T> using TypeOf = typename T::type;
template<class T, class = void>
struct HasAlias { static constexpr bool value = false; };
template<class T>
struct HasAlias<T, void_t<TypeOf<T>>> { static constexpr bool value = true; };

template<class T, class = typename T::type>
struct DefaultHolder {};
template<class T, class = void>
struct HasDefault { static constexpr bool value = false; };
template<class T>
struct HasDefault<T, void_t<DefaultHolder<T>>> { static constexpr bool value = true; };

template<class T, class = void>
struct HasTemplate { static constexpr bool value = false; };
template<class T>
struct HasTemplate<T, void_t<typename T::template not_tmpl<int>>> {
  static constexpr bool value = true;
};

template<class T, class = void>
struct HasMemberVal { static constexpr bool value = false; };
template<class T>
struct HasMemberVal<T, void_t<decltype(declval<T>().Nested)>> {
  static constexpr bool value = true;
};

template<class T, class = void>
struct HasNestedQual { static constexpr bool value = false; };
template<class T>
struct HasNestedQual<T, void_t<typename T::type::inner>> {
  static constexpr bool value = true;
};

template<class T, class = void>
struct HasStructTag { static constexpr bool value = false; };
template<class T>
struct HasStructTag<T, void_t<struct T::Kind>> {
  static constexpr bool value = true;
};

static_assert(!HasType<X>::value);
static_assert(!HasAlias<X>::value);
static_assert(!HasDefault<X>::value);
static_assert(!HasTemplate<X>::value);
static_assert(!HasMemberVal<X>::value);
static_assert(!HasNestedQual<X>::value);
static_assert(!HasStructTag<X>::value);
