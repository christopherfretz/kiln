module;
#include "template-redecl-classes.h"
export module template_redecl_classes;
export using ::First, ::Middle, ::Def, ::AlignFirst, ::UnionFirst, ::ClassFirst, ::Both,
    ::StrictFirst, ::StrictLast, ::Steps, ::Keyword, ::GnuThenKeyword, ::DepFirst, ::DepDef,
    ::DepLast, ::DepPacked, ::After, ::Friend, ::Outer, ::Spec, ::local_class, ::local_size;
// The explicit specializations are kept by their use.
export using Kept = decltype(sizeof(Outer<short>::M) + sizeof(Outer<long>::A) +
                             sizeof(Outer<short>::MT<int>) + sizeof(Spec<char>) +
                             sizeof(Spec<long>) + sizeof(Spec<short>));
// Specializations completed in the module unit.
export inline constexpr int completed =
    sizeof(StrictFirst<int>) + sizeof(StrictLast<int>) + sizeof(DepFirst<int>) +
    sizeof(DepDef<int>) + sizeof(DepLast<int>) + sizeof(DepPacked<int>) + sizeof(Outer<int>::A);
