// [meta.reflection.define.aggregate], [module.interface] (WP-4401, WP-4402):
// Exported `data_member_spec` and pointer reflections carrying GNU aligned-
// typedef alignment survive kind-1 and kind-2 BMI serialization intact.
// (A reflection module unit with a global module fragment does not emit a
// declaration image.)
module;
#include "kiln_meta.h"
namespace std::meta {
consteval info remove_pointer(info);
}
export module carried_aligned_dms;

using std::meta::data_member_spec;
using std::meta::info;
using std::meta::remove_pointer;

typedef int A8 __attribute__((aligned(16)));
typedef A8* APtrA8 __attribute__((aligned(32)));

export constexpr info dms_a8 = data_member_spec(^^A8, {.name = "a"});
export constexpr info dms_const_a8 = data_member_spec(^^const A8, {.name = "b"});
export constexpr info dms_remptr_a8 = data_member_spec(remove_pointer(^^A8*), {.name = "c"});
export constexpr info dms_aptra8 = data_member_spec(^^APtrA8, {.name = "p"});
export constexpr info refl_a8_ptr = ^^A8*;
export constexpr info refl_const_aptra8 = ^^const APtrA8;
