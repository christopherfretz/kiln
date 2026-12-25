// [temp.point]/7: the module's unit requires specializations of templates of the
// global module that it does not define. The importer defines the templates, so it
// makes these instantiations at its end; they find the friend of the class of the
// private module fragment, as the module's unit required them, and so does what
// they require. Another unit has the explicit instantiations ([temp.pre]/10). The
// importer does not import it: the class is reachable in the module only (WP-6408).
//@ expect: run
//@ std: c++20
//@ module: fcl=Inputs/friend-class-defined-later.cppm
//@ module: fcl_instances=Inputs/friend-class-defined-later-instances.cppm
#include "Inputs/friend-class-defined-later.h"
import fcl;
#include "Inputs/friend-class-defined-later-definitions.h"

int main() { return in() == 3 ? 0 : 1; }
