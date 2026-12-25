#pragma once
struct S { int v; };
template <class T> int later(T &t);
template <class T> struct V { T *p; V(T *p) : p(p) {} virtual int f() { return g(*p); } virtual ~V() {} };
