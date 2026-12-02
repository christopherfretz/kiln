#pragma once

template<class F> constexpr int call(F f) { return f(); }
struct S {
  template<class T> friend int ft(T, S, int x = call([] { return 2; })) {
    return x * 100 + call([] { return 20; });
  }
};
template<class U> struct R {
  template<class T> friend int fr(T, R, int x = call([] { return 3; })) {
    return x * 100 + call([] { return 30; });
  }
};
