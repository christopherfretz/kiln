// [basic.link]/11: a qualified definition in the importer does not define the
// variable that an instantiation of a module's template declares at block scope,
// exported or not; it defines the variable of an explicit specialization in the
// importer. WP-5751.
//@ expect: compile-fail
//@ std: c++20
//@ module: be_e=Inputs/block-extern-exported.cppm
//@ skip(clang): clang 19 and 22 name the attachment instead
//@ strict-diags
//@ diag: 14:9 error "no member named 'qv' in namespace 'ns'"
//@ diag: 16:9 error "no member named 'lv' in namespace 'ns'"
import be_e;
static_assert(ns::exported(1) == 1);
int ns::qv = 1;
static_assert(ns::in_lambda<int> == 1);
int ns::lv = 1;
template <> constexpr int ns::specialized(int) { extern int sv; return 2; }
static_assert(ns::specialized(1) == 2);
int ns::sv = 1;
