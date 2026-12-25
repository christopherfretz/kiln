#pragma once
// Every object of these classes counts its construction and destruction.
inline int made, gone;
struct P {
  int id;
  P(int n) : id(n) { ++made; }
  P(const P &) = delete;
  virtual ~P() { ++gone; }
};
struct A { P p; int more; };

template<int I> P plain = P(I);
template<int I> const P constant = P(I);
template<int I> inline P inl = P(I);
template<int I> thread_local P tls = P(I);
template<int I> inline thread_local P itls = P(I);
template<int I> P arr[2] = {P(I), P(I + 1)};
template<int I> A agg = {P(I), I};
template<class U> P part = P(0);
template<class U> P part<U *> = P(sizeof(U));
template<int I> [[gnu::used]] int kept = I;
struct M {
  template<int I> static inline P in = P(I);
  template<int I> static P out;
  template<int I> static inline thread_local P tl = P(I);
};
template<int I> P M::out = P(I);
template<class U> struct S { static P m; static inline P im = P(7); };
template<class U> P S<U>::m = P(8);

int named();
int used();
