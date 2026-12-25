// Uses of the source-location builtins inside macro invocations, every
// declaration of which a declaration image carries (macro-end-module{,-image}-run.cpp).
export module macro_end;
export struct P { unsigned l, c; const char *f = ""; };
#define HID(...) __VA_ARGS__
export inline constexpr P pos(unsigned l = __builtin_LINE(), unsigned c = __builtin_COLUMN(), const char *f = __builtin_FILE()) { return {l, c, f}; }
export inline constexpr P h1 = HID( pos()  );
export template <class T> P h4() { return HID( pos() ); }
export template <class T> P h6(T, P p = HID( pos()  )) { return p; }
export struct Agg { unsigned l = HID( __builtin_LINE() ), c = __builtin_COLUMN(); const char *f = HID( __builtin_FILE()  ); P p = HID( pos()  ); };
export inline P h7() { Agg a = HID( Agg{}  ); return {a.l, a.c, a.f}; }
export constexpr P ag(Agg a) { return {a.l, a.c, a.f}; }
export inline int h9() { return HID(
  __builtin_LINE()
  ) * 1000 + HID( __builtin_COLUMN()  ); }
export inline constexpr int h10 = HID( __builtin_COLUMN()  );
export template <int> struct NTT; export using Alias = int[HID( __builtin_COLUMN()  )];
