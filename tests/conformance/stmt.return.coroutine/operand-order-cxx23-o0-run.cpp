// [stmt.return.coroutine]/2, [expr.yield]/1, [expr.await]/3,
// [class.temporary]/4: in an instantiated coroutine the operand's temporaries
// outlive the call of the promise's function, as outside a template
// (C++23, -O0).
//@ expect: run
//@ std: c++23
//@ args: -O0
//@ stdout-file: Inputs/operand-order.txt
#include "Inputs/operand-order.h"
