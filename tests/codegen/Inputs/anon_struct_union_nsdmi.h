// The unions of anon_struct_union_nsdmi_pch.cpp, from a precompiled header.
union PU { struct { float x = 1, y = 2; }; float v[2]; };
struct PC { union { struct { int x = 3, y = 4; }; int v[2]; }; };
inline float pch_prefix() { PU u; return u.x + u.y; }
