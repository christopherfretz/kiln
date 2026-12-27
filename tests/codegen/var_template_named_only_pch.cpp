//@ pch: Inputs/var_template_named_only.h
// WP-5674: as var_template_named_only.cpp with one half in a precompiled
// header: `<1>` is named there and used here, `<2>` the reverse, `<3>` is only
// named here.
unsigned long names = sizeof(plain<2>) + sizeof(internal<2>) + sizeof(inl<2>) + sizeof(kept<2>) + sizeof(M::in<2>) +
                      sizeof(plain<3>) + sizeof(internal<3>) + sizeof(inl<3>) + sizeof(kept<3>) + sizeof(M::in<3>);
int uses() { return pch_uses() + plain<1>.id + internal<1>.id + inl<1>.id + kept<1> + M::in<1>.id; }
