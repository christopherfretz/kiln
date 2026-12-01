// The module unit of enclosing-udir-module-image.cpp and
// enclosing-udir-module-replay.cpp: using-directives at namespace scope
// and in an inline function's body hold their names (spec/ast.md §18.3,
// WP-3901), carried by the image.
export module udir_mod;
namespace inner_ns {
export int k = 3;
}
namespace hold {
using namespace inner_ns;
int r = k;
} // namespace hold
export inline int via() {
  using namespace ::inner_ns;
  return k;
}
