#pragma once
struct S { int v; };
template <class T> int later(T &t);
template <class T> int run(T &t) { return later(t); }
