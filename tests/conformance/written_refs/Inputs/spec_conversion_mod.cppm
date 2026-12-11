export module scv;
export enum E { A = 1 };
export template <class X> struct G {
  static constexpr int touch = sizeof(X);
  static constexpr bool b = sizeof(X);
  static constexpr int e = A;
};
export template <class X> int f(X x, int q = sizeof(X), long l = A) { return q + (int)l; }
export template <class X> constexpr long vt = sizeof(X);
export inline int module_use() { return G<int>::touch + G<int>::b + G<int>::e + f<int>(1) + (int)vt<int>; }
