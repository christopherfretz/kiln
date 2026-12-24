// [class.abstract]/3, [meta.unary.prop]: a conversion function that returns
// an abstract class cannot be called, so a trait that asks about the
// conversion is false (2), in a template and outside one.
//@ std: c++20
//@ skip(kiln): WP-5869, kiln accepts the call and answers 1 (nothrow-trait-abstract-class-kiln.cpp)
namespace assignable {
#define TRAIT __is_nothrow_assignable(Z &, W)
#include "Inputs/nothrow-trait-abstract-class.h"
#undef TRAIT
}
namespace constructible {
#define TRAIT __is_nothrow_constructible(const Z &, W)
#include "Inputs/nothrow-trait-abstract-class.h"
#undef TRAIT
}

static_assert(assignable::variable_template::n == 2);
static_assert(assignable::constexpr_if::n == 2);
static_assert(assignable::return_value::n == 2);
static_assert(assignable::static_member::n == 2);
static_assert(assignable::enumerator::n == 2);
static_assert(assignable::concept_definition::n == 2);
static_assert(assignable::noexcept_specifier::n == 2);
static_assert(assignable::default_argument::n == 2);
static_assert(assignable::template_argument::n == 2);
static_assert(assignable::array_bound::n == 2);
static_assert(assignable::member_function::n == 2);
static_assert(assignable::generic_lambda::n == 2);
static_assert(assignable::use_between::n == 2);
static_assert(assignable::outside::n == 2);

static_assert(constructible::variable_template::n == 2);
static_assert(constructible::constexpr_if::n == 2);
static_assert(constructible::return_value::n == 2);
static_assert(constructible::static_member::n == 2);
static_assert(constructible::enumerator::n == 2);
static_assert(constructible::concept_definition::n == 2);
static_assert(constructible::noexcept_specifier::n == 2);
static_assert(constructible::default_argument::n == 2);
static_assert(constructible::template_argument::n == 2);
static_assert(constructible::array_bound::n == 2);
static_assert(constructible::member_function::n == 2);
static_assert(constructible::generic_lambda::n == 2);
static_assert(constructible::use_between::n == 2);
static_assert(constructible::outside::n == 2);
