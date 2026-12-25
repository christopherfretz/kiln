// A partial specialization chosen through a default argument that asks whether
// a constructor throws, used in a base clause and in another template's
// default argument (WP-5066, WP-5067): each `PartialMatch` key has its places
// and a zero account.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: attempt-nested-wrap-default.refs

struct Thrower { Thrower() noexcept(false); };
struct NoThrow { NoThrow() noexcept; };
template <class T, bool B = noexcept(T())> struct Wrap { char c[1]; };
template <class T> struct Wrap<T, true> { char c[2]; };
template <int N> struct Size { static constexpr int n = N; };

// In a base clause.
template <class T> struct UseSz : Size<sizeof(Wrap<T>)> {};
static_assert(UseSz<Thrower>::n == 1);
static_assert(UseSz<NoThrow>::n == 2);

// In a default argument, which a partial specialization's use then reads.
template <class T, int N = sizeof(Wrap<T>)> struct NW { static constexpr int n = 10; };
template <class T> struct NW<T, 2> { static constexpr int n = 20; };
template <class T> struct UseNW : Size<NW<T>::n> {};
static_assert(UseNW<Thrower>::n == 10);
static_assert(UseNW<NoThrow>::n == 20);

// The same as a member of a class template, named with `template`.
template <class T> struct Out {
  template <class U, bool B = noexcept(U())> struct NW { static constexpr int n = 1; };
  template <class U> struct NW<U, true> { static constexpr int n = 2; };
};
template <class T> struct UseOut { static constexpr int n = Out<int>::template NW<T>::n; };
template <class T> struct UseDep { static constexpr int n = Out<T>::template NW<T>::n; };
static_assert(UseOut<Thrower>::n + UseDep<Thrower>::n == 2);
static_assert(UseOut<NoThrow>::n + UseDep<NoThrow>::n == 4);
