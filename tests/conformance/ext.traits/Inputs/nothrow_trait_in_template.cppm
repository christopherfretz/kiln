export module nothrow_trait_in_template;
export {
#include "nothrow-trait-in-template.h"
}
export {
  inline constexpr int exported = variable_ctor::v<int> ? 1 : 2;
  template <class T> constexpr int exported_template = variable_copy::v<T> ? 1 : 2;
  enum Exported { enumerator = variable_assign::v<int> ? 1 : 2 };
}
