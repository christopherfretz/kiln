export module m;
export template <class T> constexpr int f(T) { return 2; }
export enum E { e1 = f(0) };
