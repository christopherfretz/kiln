#pragma once
int start(int);
template <int I> struct G { int f = start(I); };
inline G<0> inline_var{};
struct S { static inline G<1> member{}; };
inline auto capture = [i = start(2)] { return i; };
template <class T> struct T1 { static inline G<3> member{}; };
