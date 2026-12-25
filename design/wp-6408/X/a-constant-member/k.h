#pragma once
struct S { int v; };
template <class T> struct C { static const int v; };
template <class T> int run(T &) { return C<T>::v; }
