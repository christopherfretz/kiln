namespace N { struct X {}; struct Y {}; }
struct Explicit {};
struct Field { using Type = N::X; };

template<class T> concept HasBar = requires(T t) { bar(t); };
template<class T> constexpr bool flag = (HasBar<T>);
template<> constexpr bool flag<Explicit> = true;
template<class T> constexpr bool projected = HasBar<typename T::Type>;
template<class T> constexpr bool fixed = true;

#ifdef PROOF
namespace N { void bar(X); void bar(Y); }
constexpr bool expected = true;
#else
constexpr bool expected = false;
#endif

#ifdef WARM
static_assert(flag<N::X> == expected);
#endif
static_assert(flag<N::Y> == expected);

template<class T, int> concept K = flag<T>;
template<class T> concept Warm = flag<T>;
template<class T> concept Projected = projected<T>;
template<class T> concept ExplicitValue = flag<T>;
template<class T> concept Fixed = fixed<T>;
template<class T> concept Unevaluated = requires { flag<T>; };

static_assert(K<N::X, 0> == expected);
static_assert(K<N::X, 1> == expected);
static_assert(Warm<N::Y> == expected);
static_assert(Projected<Field> == expected);
static_assert(ExplicitValue<Explicit>);
static_assert(Fixed<N::X>);
static_assert(Unevaluated<N::X>);
