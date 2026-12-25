//@ expect: run
//@ std: c++20
//@ stdout: 0 0 0 0 0 0 0 0 0
//@ stdout: 5 5 5
// WP-6004: a static data member of a class template instance that may be
// constant is not started where an instantiation only names it in an unevaluated
// operand ([temp.inst]/4): a plugin whose `id` a constraint asks for did register
// itself. A use beside such an operand starts it as before.
#include "Inputs/static-member-unevaluated.h"
#include "Inputs/static-member-unevaluated-check.h"
