// Written references (spec/ast.md §18.4, §18.16.4, WP-4236):
// - A using-declarator introducing an overload set split across multiple
//   namespace openings records every found declaration as a route on its
//   `using-decl` row (all selected by `route_selected`).
// - `using a::f, b::g;` produces one `Using` declaration per declarator, each
//   holding its own qualifier and terminal `using-decl` rows.
// - `using enum lib::Color;` records `Color` with role `using-decl` and claims
//   its rows under the `UsingEnum` declaration.
//@ written-refs: using-decl-overload-routes.refs
//@ std: c++20

namespace legacy {
namespace a {
inline int f(int) { return 1; }
} // namespace a
} // namespace legacy

namespace legacy {
namespace a {
inline int f(long) { return 2; }
} // namespace a
namespace b {
inline int g() { return 3; }
enum class Color { red, blue };
} // namespace b
} // namespace legacy

namespace legacy {
using a::f;
using a::f, b::g;
using enum b::Color;
inline int use() { return f(1L) + g() + static_cast<int>(red); }
} // namespace legacy

namespace same_ty {
namespace x {
struct S {};
} // namespace x
namespace y {
typedef x::S S;
} // namespace y
namespace y2 {
typedef x::S S;
} // namespace y2
namespace z {
using namespace y;
using namespace y2;
} // namespace z
using z::S;
} // namespace same_ty
