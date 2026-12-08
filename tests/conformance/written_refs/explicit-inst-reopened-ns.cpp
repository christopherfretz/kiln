// [temp.explicit]/2, [namespace.def] (spec/ast.md §4.1, WP-4738):
// an explicit instantiation definition written in a reopened namespace in the
// main file (`main.cpp`) owns its own redeclaration in that opening, so its
// `written_refs` `spec-target` entry (`in=legacy::cl::Box@2:50`) and its
// `lexical_ctx` / `written_ns` name `main.cpp`'s `namespace cl` opening rather
// than the header's opening (`explicit_inst_reopened_ns_hdr.h:2`), while the
// header's `extern template` keeps its own header opening.
//@ written-refs: explicit-inst-reopened-ns.refs
#include "Inputs/explicit_inst_reopened_ns_hdr.h"
namespace legacy { namespace cl { template class Box<int>; } }
int main() { return legacy::cl::Box<int>{legacy::unrelated()}.value; }
