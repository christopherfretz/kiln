// The unions of anon_struct_union_nsdmi_module.cpp, from a module interface.
export module anon_struct_union_nsdmi;
export union MU { struct { float x = 1, y = 2; }; float v[2]; };
export struct MC { union { struct { int x = 3, y = 4; }; int v[2]; }; };
export inline float mod_inline() { MU u; return u.x + u.y; }
