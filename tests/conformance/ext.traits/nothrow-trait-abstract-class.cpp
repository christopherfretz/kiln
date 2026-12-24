// [class.abstract]/3, [meta.unary.prop]: a conversion function that returns
// an abstract class cannot be called, so a trait that asks about the
// conversion is false (2), in a template and outside one, whether or not the
// destructor of the class is trivial (WP-5869).
//@ std: c++20
namespace assignable {
#define TRAIT(Z, W) __is_nothrow_assignable(Z &, W)
#define MEMBER X x;
#include "Inputs/nothrow-trait-abstract-class.h"
}
namespace assignable_trivial_destructor {
#define TRAIT(Z, W) __is_nothrow_assignable(Z &, W)
#define MEMBER
#include "Inputs/nothrow-trait-abstract-class.h"
}
namespace constructible {
#define TRAIT(Z, W) __is_nothrow_constructible(const Z &, W)
#define MEMBER X x;
#include "Inputs/nothrow-trait-abstract-class.h"
}
namespace constructible_trivial_destructor {
#define TRAIT(Z, W) __is_nothrow_constructible(const Z &, W)
#define MEMBER
#include "Inputs/nothrow-trait-abstract-class.h"
}
