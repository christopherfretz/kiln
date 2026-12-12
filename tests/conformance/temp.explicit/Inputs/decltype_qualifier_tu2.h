#pragma once

struct A {
  template <class T> struct B { int f() { return 42; } };
  template <class T> union U { T x; int h() { return 9; } };
};

template <class T> struct Outer {
  struct Inner {
    int k() { return 3; }
    template <class U> struct Deep { int d() { return 11; } };
  };
  template <class U> struct Sub { int m() { return 5; } };
};

extern A a;
extern Outer<int> o;
