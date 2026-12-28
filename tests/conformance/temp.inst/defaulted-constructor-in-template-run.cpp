// [except.spec]/13, [temp.inst]/11 (WP-5852): a use of a default constructor
// needs its implicit exception specification, also in the definition of a
// template that nothing instantiates, and that instantiates the default
// member initializers of the class. So the variables they name start there,
// although the constructor, which is not constexpr, is not defined. One with a
// written specification reads none of them. As clang 19 and 22; GCC 13 and 14
// start nothing for such a definition.
//@ expect: run
//@ std: c++17
#include "Inputs/defaulted-constructor-in-template.h"
