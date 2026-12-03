// [meta.reflection.layout], [module.interface]: values evaluated by
// the producer carry type identity and aligned typedef layout.
module;
#include "kiln_meta.h"
export module carried_aligned_reflections;
using std::meta::info;
typedef int Aligned [[gnu::aligned(16)]];
Aligned x;
export constexpr info from_cv = ^^const Aligned;
export constexpr info from_decltype = ^^decltype(x);
export struct ReflectedBox { info r; };
export constexpr ReflectedBox boxed{from_decltype};
export constexpr info wrapped = std::meta::reflect_constant(from_cv);
