// Written-reference enclosing holders for single-line macro explicit
// instantiations of class-template static data members and member functions
// with typedef-qualified class names (spec/ast.md §18.3, WP-5011, WP-5021):
// every written name in both explicit instantiations (`RC::node`,
// `Registry<RC::type>`, `RC::type`, `Head`, `add_node`) is held by the
// directive's instantiated member declaration (with parameter types held by
// their `ParmVar` adopted onto that member declaration), never `namespace legacy`.
//@ std: c++20
//@ written-refs: explicit-inst-macro-registry.refs
#include "Inputs/explicit_inst_macro_registry.h"
using namespace legacy;
INSTREG(GCRegistry)
EXTERN_INSTREG(GCRegistry2)
namespace legacy {
template GCRegistry2::node *GCRegistry2::Head;
template void GCRegistry2::add_node(GCRegistry2::node*);
}
int user() { return Registry<GCS>::Head ? 1 : 0; }
