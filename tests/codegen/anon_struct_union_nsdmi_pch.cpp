//@ pch: Inputs/anon_struct_union_nsdmi.h
// WP-4327: the default member initializers of an anonymous struct inside a
// union, through a precompiled header: the restored unions keep their
// non-trivial default constructors (-std=c++26, P3074R7).
float use_pch() { PU u; PC c; return pch_prefix() + u.x + u.y + float(c.x + c.y); }
