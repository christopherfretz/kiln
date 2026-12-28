//@ module: mod_var_template_named_only=Inputs/mod_var_template_named_only.cppm
// WP-5674: as var_template_named_only_pch.cpp for the importer of a module
// interface.
import mod_var_template_named_only;
unsigned long names = sizeof(plain<2>) + sizeof(inl<2>) + sizeof(kept<2>) + sizeof(M::in<2>) +
                      sizeof(plain<3>) + sizeof(inl<3>) + sizeof(kept<3>) + sizeof(M::in<3>);
int uses() { return module_uses() + plain<1>.id + inl<1>.id + kept<1> + M::in<1>.id; }
unsigned long again() { return module_names(); }
