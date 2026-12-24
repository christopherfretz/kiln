// [temp.constr.normal]/1.4, [implimits]: each argument asks for the normal
// form again, and the chain is longer than the instantiation depth limit. It
// stops with that limit's error, not with a stack overflow (WP-5802).
//@ expect: compile-fail
//@ std: c++20
//@ args: -ftemplate-depth=16
//@ skip(clang): clang 22 does not end the recursion with one concept-id either and stops at 1024 elsewhere; clang 19 accepts
//@ diag: 19:29 fatal "recursive template instantiation exceeded maximum depth of 16"
struct Z { static constexpr bool v = true; };
template <class T> concept V = T::v;
template <class T> concept Any = true;
template <class T> concept Ok = sizeof(T) > 0;
#define NEXT(I) template <class A, class T> concept N##I = Any<decltype(q(A{}, I))>
NEXT(0); NEXT(1); NEXT(2); NEXT(3); NEXT(4);
NEXT(5); NEXT(6); NEXT(7); NEXT(8); NEXT(9);
NEXT(10); NEXT(11); NEXT(12); NEXT(13); NEXT(14);
NEXT(15); NEXT(16); NEXT(17); NEXT(18); NEXT(19);
template <class T> requires Ok<T> constexpr int q(T, int) { return 1; }
template <class T> requires (Ok<T> && (V<T>
                             || N0<Z, T> || N1<Z, T> || N2<Z, T> || N3<Z, T> || N4<Z, T>
                             || N5<Z, T> || N6<Z, T> || N7<Z, T> || N8<Z, T> || N9<Z, T>
                             || N10<Z, T> || N11<Z, T> || N12<Z, T> || N13<Z, T> || N14<Z, T>
                             || N15<Z, T> || N16<Z, T> || N17<Z, T> || N18<Z, T> || N19<Z, T>))
constexpr int q(T, int) { return 2; }
int i = q(Z{}, 1);
