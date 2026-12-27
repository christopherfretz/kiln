// The direct calls of a defaulted assignment operator
// ([class.copy.assign]/12) survive a precompiled header that holds the
// operator's body.
//@ pch: Inputs/implicit_assign_virtual.h
void use(D &a, D &b) { assign(a, b); }
