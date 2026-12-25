#pragma once
struct S { int v; };
template <class T> constexpr int cf(const T &t);
template <class T> int run(T &t) { return cf(t); }
