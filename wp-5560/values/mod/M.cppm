export module M;
export using info = decltype(^^int);
export namespace legacy {
  struct T { int m; }; void on_open(); void on_open(int); using A = T;
  template<class U> struct Tm { }; template<class U> void ft(U) { } namespace inner { }
}
export namespace la = legacy::inner;
export template<info R> concept NotNull = R != info{};
export template<info R> struct Gen { using Y = int; };
export template<info R> requires NotNull<R> inline void hits() { }
export inline constexpr info hv = ^^legacy::T;
export inline constexpr info hf = ^^legacy::ft<int>;
export inline Gen<^^legacy::T> hg;
export inline void hu() { hits<^^legacy::T>(); }
