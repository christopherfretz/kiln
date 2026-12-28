// p3-member-qualifier-destructor-run.cpp at level 19, where clang 19 rejects each
// form whose `S` the class of the instantiation supplies ("use of undeclared
// identifier 'N'") and kiln follows [basic.lookup.qual.general]/2-4 as at 22
// (WP-5792).
//@ expect: run
//@ args: -fclang-compat=19
//@ skip(clang): clang 19 rejects the forms, and the option is kiln's
//@ stdout: object=2 pointer=2 local=2 local_pointer=2 member_class=2 two_names=2 alias_template=2 injected=2 only_in_class=2 first_only_in_class=2 same=1 closed=1 this_object=1
#include "p3-member-qualifier-destructor-run.cpp"
