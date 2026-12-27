// WP-6004: a variable template declared as an array of unknown bound and never
// defined: its type comes from no initializer here, so an odr-use is reported as
// for any other type (clang InstantiateVariableDefinition).
//@ strict-diags
//@ diag: 9:18 warning "instantiation of variable 'a<int>' required here, but no definition is available"
//@ diag: 8:31 note "forward declaration of template entity is here"
//@ diag: 9:18 note "add an explicit instantiation declaration to suppress this warning if 'a<int>' is explicitly instantiated in another translation unit"
template <class T> extern int a[];
int u() { return a<int>[0]; }
