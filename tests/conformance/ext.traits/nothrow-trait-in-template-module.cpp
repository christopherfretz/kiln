// nothrow-trait-in-template.cpp with the templates in a module interface
// unit and their first use here, and constants the interface computed from
// them, as array bounds and at run time (WP-5832).
//@ std: c++20
//@ expect: run
//@ module: nothrow_trait_in_template=Inputs/nothrow_trait_in_template.cppm
import nothrow_trait_in_template;

static_assert(variable_ctor::v<char> && !variable_ctor_t::v<char>);
static_assert(variable_assign::v<char> && !variable_assign_t::v<char>);
static_assert(member_init::M<char>::v && !member_init_t::M<char>::v);
static_assert(member_spec::M<char>::e && !member_spec_t::M<char>::e);
static_assert(function_base::f<char>() && !function_base_t::f<char>());
static_assert(noexcept(specifier_copy::f<char>()) && !noexcept(specifier_copy_t::f<char>()));

int bounds[exported + exported_template<int> * 10 + exported_assign * 100];
static_assert(sizeof(bounds) == 111 * sizeof(int));
int main() { return exported + exported_template<long> * 10 + exported_assign * 100 == 111 ? 0 : 1; }
