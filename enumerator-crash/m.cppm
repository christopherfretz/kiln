export module m;
export template <class C> constexpr int q = 1;
export enum E { e = q<short> };
