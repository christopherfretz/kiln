#pragma once
struct S { int v; };
template <class T> struct Inc;
template <class T> int run(T &) { return Inc<T>::f(); }
