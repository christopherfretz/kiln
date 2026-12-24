#pragma once
// Substituting an argument of a concept-id compares the functions whose
// normal form that concept-id is part of. In each namespace the last `q` is the more constrained one at every depth, so `H<Z>::n`, which a
// class computes while the comparison runs, is 1 and stays 1.
template <class T> concept V = T::v;
template <class T> concept W = T::w;
template <class T> concept Any = true;
template <class T> concept Ok = sizeof(T) > 0;
struct Base { static constexpr bool v = true; static constexpr bool w = true; };

// `n` is 1 when a call of `q` finds a best function, 8 when it does not.
#define ASK_IN_A_CLASS                                                              \
  struct Z : Base {};                                                               \
  template <class X> auto p(X x, int) -> decltype(q(x, 1), char{});                 \
  template <class X> long p(X, long);                                               \
  template <class X> struct H { static constexpr int n = sizeof(p(X{}, 1)); using x = char[n]; }

namespace both_constrained {
ASK_IN_A_CLASS;
template <class A, class T> concept Nx = Any<typename H<A>::x>;
template <class T> requires Ok<T> constexpr int q(T, int) { return 1; }
template <class T> requires (Ok<T> && (V<T> || Nx<Z, T>)) constexpr int q(T, int) { return 2; }
inline int arr[q(Z{}, 1)];
static_assert(sizeof(arr) == 2 * sizeof(int));
static_assert(H<Z>::n == 1);
}

namespace one_unconstrained {
ASK_IN_A_CLASS;
template <class A, class T> concept Nx = Any<typename H<A>::x>;
template <class T> constexpr int q(T, int) { return 1; }
template <class T> requires (V<T> || Nx<Z, T>) constexpr int q(T, int) { return 2; }
inline int arr[q(Z{}, 1)];
static_assert(sizeof(arr) == 2 * sizeof(int));
static_assert(H<Z>::n == 1);
}

// Without a class: the argument is computed again for each question.
namespace an_expression {
struct Z : Base {};
template <class A, class T> concept Nx = Any<decltype(q(A{}, 1))>;
template <class T> constexpr int q(T, int) { return 1; }
template <class T> requires (V<T> || Nx<Z, T>) constexpr int q(T, int) { return 2; }
inline int arr[q(Z{}, 1)];
static_assert(sizeof(arr) == 2 * sizeof(int));
}

// Both functions name the concept-id: it is the same atom in both, and the
// normal form of the function that did not start is not kept either.
namespace named_by_both {
ASK_IN_A_CLASS;
template <class A, class T> concept Nx = Any<typename H<A>::x>;
template <class T> requires (Ok<T> && (V<T> || Nx<Z, T>)) constexpr int q(T, int) { return 1; }
template <class T> requires (Ok<T> && (V<T> || Nx<Z, T>) && W<T>)
constexpr int q(T, int) { return 2; }
template <class T> requires (Ok<T> && (V<T> || Nx<Z, T>) && W<T> && Any<T>)
constexpr int q(T, int) { return 3; }
static_assert(q(Z{}, 1) == 3);
static_assert(H<Z>::n == 1);
}

// #2 subsumes #1 only through the `W<T>` inside the concept being expanded.
namespace inside_the_concept {
ASK_IN_A_CLASS;
template <class A, class T> concept Nx = W<T> && Any<typename H<A>::x>;
template <class T> requires (V<T> || W<T>) constexpr int q(T, int) { return 1; }
template <class T> requires (V<T> || Nx<Z, T>) constexpr int q(T, int) { return 2; }
static_assert(q(Z{}, 1) == 2);
static_assert(H<Z>::n == 1);
}

namespace a_default_argument {
ASK_IN_A_CLASS;
template <class A, class T, class X = typename H<A>::x> concept Nx = V<T> && Any<X>;
template <class T> requires V<T> constexpr int q(T, int) { return 1; }
template <class T> requires Nx<Z, T> constexpr int q(T, int) { return 2; }
static_assert(q(Z{}, 1) == 2);
static_assert(H<Z>::n == 1);
}

namespace two_concepts {
struct Z : Base {};
template <int I, class X> auto p(X x, int) -> decltype(q(x, 1), char{});
template <int I, class X> long p(X, long);
template <class X, int I> struct H { static constexpr int n = sizeof(p<I>(X{}, 1)); using x = char[n]; };
template <class A, class T> concept N1 = Any<typename H<A, 1>::x>;
template <class A, class T> concept N2 = Any<typename H<A, 2>::x>;
template <class T> requires Ok<T*> constexpr int q(T, int) { return 1; }
template <class T> requires (Ok<T*> && (V<T> || N1<Z, T> || N2<Z, T>)) constexpr int q(T, int) { return 2; }
static_assert(q(Z{}, 1) == 2);
static_assert(H<Z, 1>::n == 1 && H<Z, 2>::n == 1);
}

// Eight concept-ids, each of which asks: the work grows with their number,
// not with the number of their orders.
namespace a_chain {
struct Z : Base {};
#define NEXT(I) template <class A, class T> concept N##I = Any<decltype(q(A{}, I))>
NEXT(0); NEXT(1); NEXT(2); NEXT(3); NEXT(4); NEXT(5); NEXT(6); NEXT(7);
template <class T> requires Ok<T> constexpr int q(T, int) { return 1; }
template <class T> requires (Ok<T> && (V<T> || N0<Z, T> || N1<Z, T> || N2<Z, T> || N3<Z, T>
                                       || N4<Z, T> || N5<Z, T> || N6<Z, T> || N7<Z, T>))
constexpr int q(T, int) { return 2; }
static_assert(q(Z{}, 1) == 2);
}
