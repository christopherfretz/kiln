#pragma once
struct S { int v; };
struct Any { template <class T> Any(T &) {} };
inline int g(Any) { return 1; }
template <class T> int later(T &t) { return g(t); }
