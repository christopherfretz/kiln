#include <meta>
import M;
constexpr info l_dms0 = data_member_spec(^^char, {.name = "local"});
void use() { hits<v_base>(); hits<v_parm>(); hits<v_ann>(); hits<v_dms>(); hits<v_val>(); hits<v_obj>(); hits<v_sub>(); }
Gen<v_base> g1; Gen<v_parm> g2; Gen<v_ann> g3; Gen<v_dms> g4; Gen<v_val> g5; Gen<v_obj> g6; Gen<v_sub> g7;
static_assert(v_base == bases_of(^^legacy::D, uc)[0]); static_assert(v_parm == parameters_of(^^legacy::T::mf)[0]);
static_assert(v_ann == annotations_of(^^legacy::An)[0]); static_assert(v_dms == data_member_spec(^^legacy::T, {.name = "x"}));
static_assert(v_val == std::meta::reflect_constant(42)); static_assert(v_obj == std::meta::reflect_object(legacy::var));
static_assert(v_sub == (^^legacy::Tm<int>));
