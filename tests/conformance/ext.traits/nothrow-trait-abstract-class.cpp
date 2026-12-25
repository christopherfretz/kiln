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
namespace constructible_rvalue {
#define TRAIT(Z, W) __is_nothrow_constructible(Z &&, W)
#define MEMBER X x;
#include "Inputs/nothrow-trait-abstract-class.h"
}
namespace constructible_rvalue_trivial_destructor {
#define TRAIT(Z, W) __is_nothrow_constructible(Z &&, W)
#define MEMBER
#include "Inputs/nothrow-trait-abstract-class.h"
}
namespace constructible_parameter {
#define TRAIT(Z, W) __is_nothrow_constructible(P, W)
#define MEMBER X x;
#include "Inputs/nothrow-trait-abstract-class.h"
}
namespace constructible_parameter_trivial_destructor {
#define TRAIT(Z, W) __is_nothrow_constructible(P, W)
#define MEMBER
#include "Inputs/nothrow-trait-abstract-class.h"
}
namespace convertible_lvalue {
#define TRAIT(Z, W) __is_nothrow_convertible(W &, const Z &)
#define MEMBER X x;
#include "Inputs/nothrow-trait-abstract-class.h"
}
namespace convertible_lvalue_trivial_destructor {
#define TRAIT(Z, W) __is_nothrow_convertible(W &, const Z &)
#define MEMBER
#include "Inputs/nothrow-trait-abstract-class.h"
}
namespace convertible_rvalue {
#define TRAIT(Z, W) __is_nothrow_convertible(W, Z &&)
#define MEMBER X x;
#include "Inputs/nothrow-trait-abstract-class.h"
}
namespace convertible_rvalue_trivial_destructor {
#define TRAIT(Z, W) __is_nothrow_convertible(W, Z &&)
#define MEMBER
#include "Inputs/nothrow-trait-abstract-class.h"
}
// kiln has the trait, but answers 0 for `__has_builtin`, as clang does.
#if defined(__KILN_MAJOR__) || __has_builtin(__is_nothrow_invocable)
namespace invocable {
#define TRAIT(Z, W) __is_nothrow_invocable(F, W)
#define MEMBER X x;
#include "Inputs/nothrow-trait-abstract-class.h"
}
namespace invocable_trivial_destructor {
#define TRAIT(Z, W) __is_nothrow_invocable(F, W)
#define MEMBER
#include "Inputs/nothrow-trait-abstract-class.h"
}
#endif
