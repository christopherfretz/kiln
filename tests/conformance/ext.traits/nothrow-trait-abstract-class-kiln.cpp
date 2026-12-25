// KNOWN WRONG, WP-5869: this file pins what kiln answers today, not what is
// right. A conversion function that returns an abstract class cannot be
// called ([class.abstract]/3), so each nothrow trait below that needs the
// conversion is false (2). kiln accepts the call and answers true (1), in a
// template since WP-5832 and outside one before it too. The right answers
// are in nothrow-trait-abstract-class.cpp: WP-5869 removes this file and
// that one's `skip(kiln)`.
//@ std: c++20
//@ skip(clang): clang 19 and 22 give the right answer, 2 (WP-5869)
//@ skip(gcc): g++ gives the right answer, 2 (WP-5869)
namespace assignable {
#define TRAIT __is_nothrow_assignable(Z &, W)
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

namespace constructible {
#define TRAIT __is_nothrow_constructible(const Z &, W)
#include "Inputs/nothrow-trait-abstract-class.h"
#undef TRAIT
}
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

namespace constructible_rvalue {
#define TRAIT __is_nothrow_constructible(Z &&, W)
#include "Inputs/nothrow-trait-abstract-class.h"
#undef TRAIT
}
static_assert(constructible_rvalue::variable_template::n == 1); // WP-5869: right is 2
static_assert(constructible_rvalue::constexpr_if::n == 1); // WP-5869: right is 2
static_assert(constructible_rvalue::return_value::n == 1); // WP-5869: right is 2
static_assert(constructible_rvalue::static_member::n == 1); // WP-5869: right is 2
static_assert(constructible_rvalue::enumerator::n == 1); // WP-5869: right is 2
static_assert(constructible_rvalue::concept_definition::n == 1); // WP-5869: right is 2
static_assert(constructible_rvalue::noexcept_specifier::n == 1); // WP-5869: right is 2
static_assert(constructible_rvalue::default_argument::n == 1); // WP-5869: right is 2
static_assert(constructible_rvalue::template_argument::n == 1); // WP-5869: right is 2
static_assert(constructible_rvalue::array_bound::n == 1); // WP-5869: right is 2
static_assert(constructible_rvalue::member_function::n == 1); // WP-5869: right is 2
static_assert(constructible_rvalue::generic_lambda::n == 1); // WP-5869: right is 2
static_assert(constructible_rvalue::use_between::n == 1); // WP-5869: right is 2
static_assert(constructible_rvalue::outside::n == 1); // WP-5869: right is 2

namespace constructible_parameter {
#define TRAIT __is_nothrow_constructible(P, W)
#include "Inputs/nothrow-trait-abstract-class.h"
#undef TRAIT
}
static_assert(constructible_parameter::variable_template::n == 1); // WP-5869: right is 2
static_assert(constructible_parameter::constexpr_if::n == 1); // WP-5869: right is 2
static_assert(constructible_parameter::return_value::n == 1); // WP-5869: right is 2
static_assert(constructible_parameter::static_member::n == 1); // WP-5869: right is 2
static_assert(constructible_parameter::enumerator::n == 1); // WP-5869: right is 2
static_assert(constructible_parameter::concept_definition::n == 1); // WP-5869: right is 2
static_assert(constructible_parameter::noexcept_specifier::n == 1); // WP-5869: right is 2
static_assert(constructible_parameter::default_argument::n == 1); // WP-5869: right is 2
static_assert(constructible_parameter::template_argument::n == 1); // WP-5869: right is 2
static_assert(constructible_parameter::array_bound::n == 1); // WP-5869: right is 2
static_assert(constructible_parameter::member_function::n == 1); // WP-5869: right is 2
static_assert(constructible_parameter::generic_lambda::n == 1); // WP-5869: right is 2
static_assert(constructible_parameter::use_between::n == 1); // WP-5869: right is 2
static_assert(constructible_parameter::outside::n == 1); // WP-5869: right is 2

namespace convertible_lvalue {
#define TRAIT __is_nothrow_convertible(W &, const Z &)
#include "Inputs/nothrow-trait-abstract-class.h"
#undef TRAIT
}
static_assert(convertible_lvalue::variable_template::n == 1); // WP-5869: right is 2
static_assert(convertible_lvalue::constexpr_if::n == 1); // WP-5869: right is 2
static_assert(convertible_lvalue::return_value::n == 1); // WP-5869: right is 2
static_assert(convertible_lvalue::static_member::n == 1); // WP-5869: right is 2
static_assert(convertible_lvalue::enumerator::n == 1); // WP-5869: right is 2
static_assert(convertible_lvalue::concept_definition::n == 1); // WP-5869: right is 2
static_assert(convertible_lvalue::noexcept_specifier::n == 1); // WP-5869: right is 2
static_assert(convertible_lvalue::default_argument::n == 1); // WP-5869: right is 2
static_assert(convertible_lvalue::template_argument::n == 1); // WP-5869: right is 2
static_assert(convertible_lvalue::array_bound::n == 1); // WP-5869: right is 2
static_assert(convertible_lvalue::member_function::n == 1); // WP-5869: right is 2
static_assert(convertible_lvalue::generic_lambda::n == 1); // WP-5869: right is 2
static_assert(convertible_lvalue::use_between::n == 1); // WP-5869: right is 2
static_assert(convertible_lvalue::outside::n == 1); // WP-5869: right is 2

namespace convertible_rvalue {
#define TRAIT __is_nothrow_convertible(W, Z &&)
#include "Inputs/nothrow-trait-abstract-class.h"
#undef TRAIT
}
static_assert(convertible_rvalue::variable_template::n == 1); // WP-5869: right is 2
static_assert(convertible_rvalue::constexpr_if::n == 1); // WP-5869: right is 2
static_assert(convertible_rvalue::return_value::n == 1); // WP-5869: right is 2
static_assert(convertible_rvalue::static_member::n == 1); // WP-5869: right is 2
static_assert(convertible_rvalue::enumerator::n == 1); // WP-5869: right is 2
static_assert(convertible_rvalue::concept_definition::n == 1); // WP-5869: right is 2
static_assert(convertible_rvalue::noexcept_specifier::n == 1); // WP-5869: right is 2
static_assert(convertible_rvalue::default_argument::n == 1); // WP-5869: right is 2
static_assert(convertible_rvalue::template_argument::n == 1); // WP-5869: right is 2
static_assert(convertible_rvalue::array_bound::n == 1); // WP-5869: right is 2
static_assert(convertible_rvalue::member_function::n == 1); // WP-5869: right is 2
static_assert(convertible_rvalue::generic_lambda::n == 1); // WP-5869: right is 2
static_assert(convertible_rvalue::use_between::n == 1); // WP-5869: right is 2
static_assert(convertible_rvalue::outside::n == 1); // WP-5869: right is 2

#if __has_builtin(__is_nothrow_invocable)
namespace invocable {
#define TRAIT __is_nothrow_invocable(F, W)
#include "Inputs/nothrow-trait-abstract-class.h"
#undef TRAIT
}
static_assert(invocable::variable_template::n == 1); // WP-5869: right is 2
static_assert(invocable::constexpr_if::n == 1); // WP-5869: right is 2
static_assert(invocable::return_value::n == 1); // WP-5869: right is 2
static_assert(invocable::static_member::n == 1); // WP-5869: right is 2
static_assert(invocable::enumerator::n == 1); // WP-5869: right is 2
static_assert(invocable::concept_definition::n == 1); // WP-5869: right is 2
static_assert(invocable::noexcept_specifier::n == 1); // WP-5869: right is 2
static_assert(invocable::default_argument::n == 1); // WP-5869: right is 2
static_assert(invocable::template_argument::n == 1); // WP-5869: right is 2
static_assert(invocable::array_bound::n == 1); // WP-5869: right is 2
static_assert(invocable::member_function::n == 1); // WP-5869: right is 2
static_assert(invocable::generic_lambda::n == 1); // WP-5869: right is 2
static_assert(invocable::use_between::n == 1); // WP-5869: right is 2
static_assert(invocable::outside::n == 1); // WP-5869: right is 2
#endif
