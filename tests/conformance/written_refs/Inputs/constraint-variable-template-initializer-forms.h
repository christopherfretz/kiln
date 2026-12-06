namespace N { struct X {}; struct Y {}; }
struct Field { using Type = N::X; };

template<class T> concept HasBar = requires(T t) { bar(t); };
template<class T> constexpr bool ok() { return HasBar<T>; }
template<class T> constexpr bool called = ok<T>();
template<class T> constexpr bool another_call = called<T>;
template<class T> constexpr bool combined = HasBar<T> && true;
template<class T> constexpr bool inner = HasBar<T>;
template<class T> constexpr bool linked = inner<T>;
template<class T> struct Tr { static constexpr bool value = HasBar<T>; };
template<class T> constexpr bool from_trait = Tr<T>::value;
template<class T> constexpr bool projected_class = Tr<typename T::Type>::value;
template<class T> constexpr bool projected_var = inner<typename T::Type>;
template<class T, class U = typename T::Type> struct Defaulted {
  static constexpr bool value = HasBar<U>;
};
template<class T> constexpr bool projected_default = Defaulted<T>::value;
template<class T> struct IsB { static constexpr bool value = ok<T>(); };
template<class T> constexpr bool is_b_v = IsB<T>::value;
template<class T> constexpr bool pure = __is_class(T);
template<class T> constexpr bool impure = __is_constructible(T);
template<class T> constexpr bool unrelated = __is_same(typename T::Type, N::X);

#ifdef PROOF
namespace N { void bar(X); void bar(Y); }
constexpr bool expected = true;
#else
constexpr bool expected = false;
#endif
#ifdef WARM
static_assert(called<N::X> == expected);
static_assert(linked<N::X> == expected);
static_assert(from_trait<N::X> == expected);
static_assert(is_b_v<N::X> == expected);
#endif

template<class T> concept Call = called<T>;
template<class T> concept AnotherCall = another_call<T>;
template<class T> concept Combine = combined<T>;
template<class T> concept Linked = linked<T>;
template<class T> concept FromTrait = from_trait<T>;
template<class T> concept ProjectedClass = projected_class<T>;
template<class T> concept ProjectedVar = projected_var<T>;
template<class T> concept ProjectedDefault = projected_default<T>;
template<class T> concept ReadIsB = is_b_v<T>;
template<class T> concept ReqIsB = requires { requires is_b_v<T>; };
template<class T> concept Pure = pure<T>;
template<class T> concept ProjectedPure = pure<typename T::Type>;
template<class T> concept Impure = impure<T>;
template<class T> concept Unrelated = unrelated<T>;

static_assert(Call<N::X> == expected);
static_assert(AnotherCall<N::X> == expected);
static_assert(Combine<N::X> == expected);
static_assert(Linked<N::X> == expected);
static_assert(FromTrait<N::X> == expected);
static_assert(ProjectedClass<Field> == expected);
static_assert(ProjectedVar<Field> == expected);
static_assert(ProjectedDefault<Field> == expected);
static_assert(ReadIsB<N::X> == expected);
static_assert(ReqIsB<N::X> == expected);
static_assert(Pure<N::X> && ProjectedPure<Field> && Impure<N::X> && Unrelated<Field>);

// Library-shaped control for an unlinked forwarding read. Selection of
// the inner constrained partial has its own rule.
template<class T> constexpr bool can_end_impl = false;
template<class T> requires requires(T& t) { { t.~T() } noexcept; }
constexpr bool can_end_impl<T> = true;
template<class T> constexpr bool can_end = can_end_impl<T>;
template<class T> concept LocalDestructible = can_end<T>;
struct Good { ~Good() noexcept; };
struct Bad { ~Bad() noexcept(false); };
static_assert(LocalDestructible<Good>);
static_assert(!LocalDestructible<Bad>);
