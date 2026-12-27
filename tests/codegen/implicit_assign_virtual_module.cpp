// The direct calls of a defaulted assignment operator
// ([class.copy.assign]/12) survive a module file that holds the operator's
// body.
//@ module: implicit_assign_virtual=Inputs/implicit_assign_virtual_module.cppm
import implicit_assign_virtual;
void use(D &a, D &b) { assign(a, b); }
