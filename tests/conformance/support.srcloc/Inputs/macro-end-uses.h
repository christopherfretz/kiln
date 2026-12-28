// Uses of the source-location builtins inside macro invocations, in a header
// that is included, precompiled or imported (macro-end-{textual,pch,header-unit}-run.cpp).
#ifndef MACRO_END_USES_H
#define MACRO_END_USES_H
#include <source_location>
struct P { unsigned l, c; const char *f; };
constexpr P from(std::source_location s) { return {s.line(), s.column(), s.file_name()}; }
#define HID(...) __VA_ARGS__
inline constexpr P pos(unsigned l = __builtin_LINE(), unsigned c = __builtin_COLUMN(), const char *f = __builtin_FILE()) { return {l, c, f}; }
inline constexpr P sl(std::source_location s = std::source_location::current()) { return from(s); }
inline constexpr P h1 = HID( pos()  );
inline constexpr P h2 = HID(
  from(std::source_location::current()) );
inline P h3() { return HID( sl()  ); }
inline P h3b() { return HID( from(std::source_location::current())  ); }
template <class T> P h4() { return HID( pos() ); }
template <class T> P h5() { return HID( from(std::source_location::current())  ); }
template <class T> P h6(T, P p = HID( pos()  )) { return p; }
struct Agg { unsigned l = HID( __builtin_LINE() ), c = __builtin_COLUMN(); const char *f = __builtin_FILE(); std::source_location s = HID( std::source_location::current()  ); };
inline P h7() { Agg a = HID( Agg{}  ); return {a.l, a.c, a.f}; }
inline P h8() { return HID( from(Agg{}.s)  ); }
constexpr P ag(Agg a) { return {a.l, a.c, a.f}; }
inline constexpr int h9 = HID( __builtin_COLUMN()  );
template <int> struct N;
template <> struct N<HID( __builtin_COLUMN()  )> { static constexpr int v = 1; };
using HA = char[HID( pos().c  )];
#endif
