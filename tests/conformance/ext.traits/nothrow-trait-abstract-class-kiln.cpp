// KNOWN WRONG, WP-5869: this file pins what kiln answers today, not what is
// right. A conversion function that returns an abstract class cannot be
// called ([class.abstract]/3), so `__is_nothrow_assignable(Z &, W)` and
// `__is_nothrow_constructible(const Z &, W)` are false (2). kiln accepts the
// call and answers true (1), in a template since WP-5832 and outside one
// before it too. The right answers are in nothrow-trait-abstract-class.cpp:
// WP-5869 removes this file and that one's `skip(kiln)`.
//@ std: c++20
//@ skip(clang): clang 19 and 22 give the right answer, 2 (WP-5869)
//@ skip(gcc): g++ gives the right answer, 2 (WP-5869)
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

static_assert(assignable::variable_template::n == 1); // WP-5869: right is 2
static_assert(assignable::constexpr_if::n == 1); // WP-5869: right is 2
static_assert(assignable::return_value::n == 1); // WP-5869: right is 2
static_assert(assignable::static_member::n == 1); // WP-5869: right is 2
static_assert(assignable::enumerator::n == 1); // WP-5869: right is 2
static_assert(assignable::concept_definition::n == 1); // WP-5869: right is 2
static_assert(assignable::noexcept_specifier::n == 1); // WP-5869: right is 2
static_assert(assignable::default_argument::n == 1); // WP-5869: right is 2
static_assert(assignable::template_argument::n == 1); // WP-5869: right is 2
static_assert(assignable::array_bound::n == 1); // WP-5869: right is 2
static_assert(assignable::member_function::n == 1); // WP-5869: right is 2
static_assert(assignable::generic_lambda::n == 1); // WP-5869: right is 2
static_assert(assignable::use_between::n == 1); // WP-5869: right is 2
static_assert(assignable::outside::n == 1); // WP-5869: right is 2

static_assert(constructible::variable_template::n == 1); // WP-5869: right is 2
static_assert(constructible::constexpr_if::n == 1); // WP-5869: right is 2
static_assert(constructible::return_value::n == 1); // WP-5869: right is 2
static_assert(constructible::static_member::n == 1); // WP-5869: right is 2
static_assert(constructible::enumerator::n == 1); // WP-5869: right is 2
static_assert(constructible::concept_definition::n == 1); // WP-5869: right is 2
static_assert(constructible::noexcept_specifier::n == 1); // WP-5869: right is 2
static_assert(constructible::default_argument::n == 1); // WP-5869: right is 2
static_assert(constructible::template_argument::n == 1); // WP-5869: right is 2
static_assert(constructible::array_bound::n == 1); // WP-5869: right is 2
static_assert(constructible::member_function::n == 1); // WP-5869: right is 2
static_assert(constructible::generic_lambda::n == 1); // WP-5869: right is 2
static_assert(constructible::use_between::n == 1); // WP-5869: right is 2
static_assert(constructible::outside::n == 1); // WP-5869: right is 2
