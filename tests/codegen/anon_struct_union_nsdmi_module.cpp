// WP-4327: the default member initializers of an anonymous struct inside a
// union, imported from a named module: the imported unions keep their
// non-trivial default constructors (-std=c++26, P3074R7).
//@ module: anon_struct_union_nsdmi=Inputs/anon_struct_union_nsdmi.cppm
import anon_struct_union_nsdmi;
float use_mod() { MU u; MC c; return mod_inline() + u.x + u.y + float(c.x + c.y); }
