// A defaulted `==` whose enumeration member is compared through an
// operator a using-declaration brings into the class's namespace
// (spec/ast.md §18.15.1, §18.16.4, WP-3957; reduced from real code): its
// subobject row is held by `legacy::S::operator==` and its routes are
// complete, the ordinary route through the using-declaration in `legacy`.
//@ std: c++20
//@ written-refs: token-less-cmp-using-decl-enum.refs
namespace ext { enum E : unsigned { ex = 1, ey = 2 }; namespace ops { constexpr bool operator==(E, E) { return true; } } }
namespace legacy { using ::ext::ops::operator==; struct S { ext::E f; bool operator==(const S &) const = default; }; }
int main() { return legacy::S{ext::ex} == legacy::S{ext::ey} ? 0 : 1; }
