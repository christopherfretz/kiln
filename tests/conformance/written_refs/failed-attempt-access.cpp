// Failed attempts set `at=` for access failures after lookup succeeds
// ([temp.deduct.general]/8, [class.access]/4).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-attempt-access.refs

template<class...> using void_t = void;
template<class T> T &&declval();

class X {
  using type = int;
  static int secret();
  int hidden;
  struct Priv {
    using inner = int;
  };
public:
  struct Box {
  private:
    Box();
  };
};

template<class T, class = void, class = void>
struct HasPrivType { static constexpr bool value = false; };
template<class T>
struct HasPrivType<T, void_t<typename T::type>, void_t<typename T::later>> {
  static constexpr bool value = true;
};

template<class T> using PrivTypeOf = typename T::type;
template<class T, class = void>
struct HasPrivAlias { static constexpr bool value = false; };
template<class T>
struct HasPrivAlias<T, void_t<PrivTypeOf<T>>> { static constexpr bool value = true; };

template<class T, class = void>
struct CanCallSecret { static constexpr bool value = false; };
template<class T>
struct CanCallSecret<T, void_t<decltype(T::secret())>> {
  static constexpr bool value = true;
};

template<class T, class = void>
struct CanReadHidden { static constexpr bool value = false; };
template<class T>
struct CanReadHidden<T, void_t<decltype(declval<T>().hidden)>> {
  static constexpr bool value = true;
};

template<class T, class = void>
struct HasPrivQual { static constexpr bool value = false; };
template<class T>
struct HasPrivQual<T, void_t<typename T::Priv::inner>> {
  static constexpr bool value = true;
};

template<class T, class = void>
struct CanConstructBox { static constexpr bool value = false; };
template<class T>
struct CanConstructBox<T, void_t<decltype(typename T::Box())>> {
  static constexpr bool value = true;
};

static_assert(!HasPrivType<X>::value);
static_assert(!HasPrivAlias<X>::value);
static_assert(!CanCallSecret<X>::value);
static_assert(!CanReadHidden<X>::value);
static_assert(!HasPrivQual<X>::value);
static_assert(!CanConstructBox<X>::value);
