//@ expect: run
//@ std: c++17
// WP-5674: a template that names a static data member or variable template
// specialization without depending on its own parameters: the variable is
// defined and starts when the template is instantiated ([temp.inst]/4, /7),
// not when it is defined. 14 forms of template by 3 kinds of variable, each
// with an instantiated twin.
#include "Inputs/var-template-start-forms.h"
#include "Inputs/var-template-start-check.h"
