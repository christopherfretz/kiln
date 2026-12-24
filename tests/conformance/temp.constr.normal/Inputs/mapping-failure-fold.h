#pragma once
struct Y { static constexpr bool v = true; };
struct Y2 : Y {};
struct Z {};
template <class T> concept V = T::v;
template <class T> concept Any = true;
template <class T> concept Ok = sizeof(T) > 0;
template <class... T> concept All = (Any<typename T::x> && ...);
template <class T> requires Ok<T> int q(T, int);
template <class T> requires (Ok<T> && (All<Z, Z> || V<T>)) int q(T, int);
template <class W> constexpr auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template <class W> constexpr int p(long) { return 2; }
inline constexpr int first = p<Y>(0) * 10 + p<Y>(0);
