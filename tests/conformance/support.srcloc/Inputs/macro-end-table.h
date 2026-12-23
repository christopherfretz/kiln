// Functions, default arguments and default member initializers that hold a
// source-location builtin, for macro-end-rows.inc and macro-end-forms.inc.
#ifndef MACRO_END_TABLE_H
#define MACRO_END_TABLE_H
#include <source_location>
#include <cstdio>
#include <cstring>
#include <memory>
struct P { unsigned l, c; const char *f; };
constexpr P mk(unsigned l, unsigned c, const char *f) { return {l, c, f}; }
constexpr P from(std::source_location s) { return {s.line(), s.column(), s.file_name()}; }
constexpr P pos(unsigned l = __builtin_LINE(), unsigned c = __builtin_COLUMN(), const char *f = __builtin_FILE()) { return {l, c, f}; }
constexpr P sl(std::source_location s = std::source_location::current()) { return from(s); }
consteval P cv(unsigned l = __builtin_LINE(), unsigned c = __builtin_COLUMN(), const char *f = __builtin_FILE()) { return {l, c, f}; }
consteval P cvs(std::source_location s = std::source_location::current()) { return from(s); }
struct Agg { unsigned l = __builtin_LINE(), c = __builtin_COLUMN(); const char *f = __builtin_FILE(); std::source_location s = std::source_location::current(); };
constexpr P ag(Agg a) { return {a.l, a.c, a.f}; }
constexpr P ags(Agg a) { return from(a.s); }
struct Ctr { unsigned l = __builtin_LINE(), c = __builtin_COLUMN(); const char *f = __builtin_FILE(); constexpr Ctr() {} constexpr P p() const { return {l, c, f}; } };
struct CA { P v; constexpr CA(std::source_location s = std::source_location::current()) : v(from(s)) {} };
struct CI { P v; constexpr CI(const char *, unsigned l = __builtin_LINE(), unsigned c = __builtin_COLUMN(), const char *f = __builtin_FILE()) : v{l, c, f} {} };
constexpr P ci(CI x) { return x.v; }
struct Fo { constexpr P operator()(unsigned l = __builtin_LINE(), unsigned c = __builtin_COLUMN(), const char *f = __builtin_FILE()) const { return {l, c, f}; } 
  constexpr P m(unsigned l = __builtin_LINE(), unsigned c = __builtin_COLUMN(), const char *f = __builtin_FILE()) const { return {l, c, f}; } };
inline constexpr Fo fo;
constexpr P outer(P p = pos()) { return p; }
constexpr P second(P, P b) { return b; }
constexpr P first(P a, P) { return a; }
template <class T> constexpr P tpos(T, unsigned l = __builtin_LINE(), unsigned c = __builtin_COLUMN(), const char *f = __builtin_FILE()) { return {l, c, f}; }
#define HID(...) __VA_ARGS__
#define DEFARGS unsigned l = __builtin_LINE(), unsigned c = __builtin_COLUMN(), const char *f = __builtin_FILE()
constexpr P mdef(DEFARGS) { return {l, c, f}; }
constexpr P mdef2(P p = HID(pos())) { return p; }
constexpr P hdr_inline() { return HID(
    pos()); }
constexpr P hdr_inline2() { return HID(
    from(std::source_location::current()) ); }
struct Row { const char *name; unsigned l, c; const char *f; };
#endif
