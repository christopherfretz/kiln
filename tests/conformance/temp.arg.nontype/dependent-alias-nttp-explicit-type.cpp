// WP-4589. A dependent argument's value and its converted type are separate.
//@ expect: compile-ok
//@ std: c++20
//@ oracle: gcc

template<int N> struct W {};
template<class A> constexpr int wv = -1;
template<int N> constexpr int wv<W<N>> = N;
template<class T> T mk();
long g(...);
int g(int);
template<class T, decltype(g(mk<T>())) N = 0> using AD = W<sizeof(N)>;

// Keep this order. The first definition formerly supplied the profile
// for the dependent conversion in the second.
template<class T> concept KN = wv<AD<int, sizeof(T)>> == sizeof(int);
template<class T> concept KN2 = wv<AD<T, sizeof(T)>> == sizeof(int);
template<class T> constexpr int vz = wv<AD<int, sizeof(T)>>;
template<class... Ts> concept KP = wv<AD<int, sizeof...(Ts)>> == sizeof(int);
template<class T> concept KS = wv<AD<int, (short)sizeof(T)>> == sizeof(int);

static_assert(KN<int>);
static_assert(KN2<int>);
static_assert(vz<int> == sizeof(int));
static_assert(KP<int, char>);
static_assert(KS<int>);

struct Other {};
static_assert(wv<AD<Other>> == sizeof(long));
static_assert(wv<AD<int>> == sizeof(int));

template<class T> concept Valid = requires { typename AD<int, T::value>; };
struct TooLarge { static constexpr unsigned long long value = 1ULL << 63; };
static_assert(!Valid<TooLarge>);
