module;
#include "template-redecl-vars.h"
export module template_redecl_vars;
export using ::align_first, ::align_dep, ::section_first, ::weak_first, ::tls_first, ::model_first,
    ::align_later, ::align_both, ::used_later, ::used_decl, ::only, ::S, ::O;
// The explicit specializations are kept by their use.
export int *kept[] = {&align_first<short>, &section_first<short>, &align_first<char>};
