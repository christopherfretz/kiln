// Same commands. clang 22 / 19 call the overload that requires C1; kiln: error: no matching function for call to f.
#include "pre.h"
#define PICK C3x
template<class T> concept C3x = T::z;
#include "reqclause.i.h"
import M;
int u = f(Y());
