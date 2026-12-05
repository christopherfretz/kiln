// WP-4530. PROOF makes the discarded substitutions select the other declarations.
//@ std: c++20
//@ expect: compile-ok
template<class A, class B> constexpr bool same = false;
template<class A> constexpr bool same<A, A> = true;

namespace call {
struct Good {};
struct Target {};
int f(Good);
#ifdef PROOF
int f(Target);
#endif
template<class T, class = int> struct K { static constexpr int n = 0; };
template<class T> struct K<T, decltype(f(T{}))> { static constexpr int n = 1; };
template<class T> auto pick(T) -> decltype(f(T{}));
long pick(...);
static_assert(K<Good>::n == 1 && same<decltype(pick(Good{})), int>);
#ifdef PROOF
static_assert(K<Target>::n == 1 && same<decltype(pick(Target{})), int>);
#else
static_assert(K<Target>::n == 0 && same<decltype(pick(Target{})), long>);
#endif
}

namespace qualifier {
struct A { int value; };
struct Good { using X = A; };
struct Target {
#ifdef PROOF
  using X = A;
#endif
};
template<class T, class> struct Q { static constexpr int n = 0; };
template<class T> struct Q<T, typename T::X> { static constexpr int n = 1; };
template<class T, auto> struct M { static constexpr int n = 0; };
template<class T, int T::X::* P> struct M<T, P> { static constexpr int n = 1; };
template<class T> int pick(T, typename T::X*);
template<class T> long pick(T, ...);
template<class T> int member(T, int T::X::*);
template<class T> long member(T, ...);
static_assert(Q<Good, A>::n == 1 && M<Good, &A::value>::n == 1);
static_assert(same<decltype(pick(Good{}, (A*)nullptr)), int>);
static_assert(same<decltype(member(Good{}, &A::value)), int>);
#ifdef PROOF
static_assert(Q<Target, A>::n == 1 && M<Target, &A::value>::n == 1);
static_assert(same<decltype(pick(Target{}, (A*)nullptr)), int>);
static_assert(same<decltype(member(Target{}, &A::value)), int>);
#else
static_assert(Q<Target, A>::n == 0 && M<Target, &A::value>::n == 0);
static_assert(same<decltype(pick(Target{}, (A*)nullptr)), long>);
static_assert(same<decltype(member(Target{}, &A::value)), long>);
#endif
}

namespace indirect {
struct Good { using X = int; };
struct Target {
#ifdef PROOF
  using X = int;
#endif
};
template<class T> using Member = typename T::X;
template<class T, class> struct K { static constexpr int n = 0; };
template<class T> struct K<T, Member<T>> { static constexpr int n = 1; };
template<class T, class> struct Shape { static constexpr int n = 0; };
template<class T> struct Shape<T, typename T::X*> { static constexpr int n = 1; };
static_assert(K<Good, int>::n == 1 && Shape<Target, int>::n == 0);
#ifdef PROOF
static_assert(K<Target, int>::n == 1);
#else
static_assert(K<Target, int>::n == 0);
#endif
}
