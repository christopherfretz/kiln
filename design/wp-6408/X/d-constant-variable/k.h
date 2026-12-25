#pragma once
struct S { int v; };
template <class T> extern const int lv;
template <class T> int run(T &) { return lv<T>; }
