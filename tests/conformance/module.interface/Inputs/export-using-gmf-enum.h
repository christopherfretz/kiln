#pragma once

enum En { ea = 4 };
inline constexpr int fe(En e) { return e; }

enum class Sc { sa = 7 };
inline constexpr int fsc(Sc s) { return static_cast<int>(s); }

typedef enum { ta = 11 } E;
inline constexpr int fte(E e) { return e; }

using U = enum { ua = 13 };

enum En2 { eb = 17 };
typedef En2 En2Td;
using En2Alias = En2;

namespace N {
enum NEn { na = 19 };
}

namespace M {
enum MEn { ma = 23 };
}

inline namespace I {
enum IEn { ia = 29 };
}

enum Fwd : int;
enum Fwd : int { fa = 31 };
