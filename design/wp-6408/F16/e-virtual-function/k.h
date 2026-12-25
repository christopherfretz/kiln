#pragma once
struct S { int v; };
template <class T> struct C { virtual int f(T &); };
template <class T> int run(C<T> *p, T &t) { C<T> *volatile q = p; return q->f(t); }
