#pragma once

struct Pair {
  int a;
  double b;
};

int next_init_value();
int init_call_count();

template <class T> struct Members {
  static inline int i = 4;
  static inline int d = next_init_value();
  static constexpr int k = 7;
  static constexpr int k2 = 8;
  static inline const int ic = 11;
  static inline int zero;
  alignas(32) static inline int aligned = 5;
  static inline Pair agg = {1, 2.5};
  static constexpr Pair cagg = {3, 4.5};
  constinit static inline int ci = 12;
  thread_local static inline int tl = 6;
};

template <class T> struct Outer {
  struct Inner {
    static inline int i = 14;
    static constexpr int k = 17;
  };
};

template <class T> struct Whole {
  static inline int i = 24;
  static inline int d = next_init_value();
  static constexpr int k = 27;
};

struct DefAddrs {
  const int *i;
  const int *d;
  const int *k;
  const int *k2;
  const int *ic;
  const int *zero;
  const int *aligned;
  const Pair *agg;
  const Pair *cagg;
  const int *ci;
  const int *tl;
  const int *inner_i;
  const int *inner_k;
  const int *whole_i;
  const int *whole_d;
  const int *whole_k;
};

DefAddrs def_addrs();
