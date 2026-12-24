// [meta.unary.prop] has no such traits; GCC's documentation of `__has_trivial_copy` and
// `__has_trivial_assign`: the class has a trivial copy constructor (copy assignment operator). WP-6272:
// for a class whose implicit member calls a non-trivial member function, or none, kiln answered yes. In
// a row, 1 and 0 are the common answer of clang 22 and 19 and g++ 13, 14 and 16.1; y and n are clang's yes
// and no where g++ says the opposite, kiln answers as clang. They differ for a `volatile` member of class
// type: g++ looks at the member's class alone.
//@ std: c++20
//@ args: -Wno-deprecated-builtins
//@ strict-diags
#include "../class.prop/Inputs/trivially-copyable-members.h"

template <class T> struct Copy { static constexpr char v = __has_trivial_copy(T) ? '1' : '0'; };
static_assert(around<Copy, X_triv>("111111011nn111111"));
static_assert(around<Copy, X_DC_n>("111111011nn111111"));
static_assert(around<Copy, X_DC_x>("111111011nn111111"));
static_assert(around<Copy, X_DC_p>("111111011nn111111"));
static_assert(around<Copy, X_CC_x>("111111011nn111111"));
static_assert(around<Copy, X_MC_n>("111111011nn111111"));
static_assert(around<Copy, X_MC_x>("111111011nn111111"));
static_assert(around<Copy, X_MC_p>("111111011nn111111"));
static_assert(around<Copy, X_CA_n>("111111011nn111111"));
static_assert(around<Copy, X_CA_x>("111111011nn111111"));
static_assert(around<Copy, X_CA_p>("111111011nn111111"));
static_assert(around<Copy, X_MA_n>("111111011nn111111"));
static_assert(around<Copy, X_MA_x>("111111011nn111111"));
static_assert(around<Copy, X_MA_p>("111111011nn111111"));
static_assert(around<Copy, X_DT_n>("111111011nn111111"));
static_assert(around<Copy, X_DT_x>("111111011nn111111"));
static_assert(around<Copy, X_DT_p>("111111011nn111111"));
static_assert(around<Copy, X_CC_MC_x>("111111011nn111111"));
static_assert(around<Copy, X_CA_MA_n>("111111011nn111111"));
static_assert(around<Copy, X_CA_MA_x>("111111011nn111111"));
static_assert(around<Copy, X_CC_CA_x>("111111011nn111111"));
static_assert(around<Copy, X_MC_MA_n>("111111011nn111111"));
static_assert(around<Copy, X_MC_MA_x>("111111011nn111111"));
static_assert(around<Copy, X_all4_x>("111111011nn111111"));
static_assert(around<Copy, X_only_CA_n>("111111011nn111111"));
static_assert(around<Copy, X_only_CC_d>("111111011nn111111"));
static_assert(around<Copy, X_moveonly_d>("111111011nn111111"));
static_assert(around<Copy, X_moveonly_n>("111111011nn111111"));
static_assert(around<Copy, X_only_MC_d>("111111011nn111111"));
static_assert(around<Copy, X_only_MC_n>("111111011nn111111"));
static_assert(around<Copy, X_only_MA_n>("111111011nn111111"));
static_assert(around<Copy, X_pair>("111111011nn111111"));
static_assert(around<Copy, X_CC_n>("00000000000010000"));
static_assert(around<Copy, X_CC_p>("00000000000010000"));
static_assert(around<Copy, X_CC_MC_n>("00000000000010000"));
static_assert(around<Copy, X_CC_CA_n>("00000000000010000"));
static_assert(around<Copy, X_all4_n>("00000000000010000"));
static_assert(around<Copy, X_only_CC_n>("00000000000010000"));
template <class T> struct Assign { static constexpr char v = __has_trivial_assign(T) ? '1' : '0'; };
static_assert(around<Assign, X_triv>("111111011nn111111"));
static_assert(around<Assign, X_DC_n>("111111011nn111111"));
static_assert(around<Assign, X_DC_x>("111111011nn111111"));
static_assert(around<Assign, X_DC_p>("111111011nn111111"));
static_assert(around<Assign, X_CC_n>("111111011nn111111"));
static_assert(around<Assign, X_CC_x>("111111011nn111111"));
static_assert(around<Assign, X_CC_p>("111111011nn111111"));
static_assert(around<Assign, X_MC_n>("111111011nn111111"));
static_assert(around<Assign, X_MC_x>("111111011nn111111"));
static_assert(around<Assign, X_MC_p>("111111011nn111111"));
static_assert(around<Assign, X_CA_x>("111111011nn111111"));
static_assert(around<Assign, X_MA_n>("111111011nn111111"));
static_assert(around<Assign, X_MA_x>("111111011nn111111"));
static_assert(around<Assign, X_MA_p>("111111011nn111111"));
static_assert(around<Assign, X_DT_n>("111111011nn111111"));
static_assert(around<Assign, X_DT_x>("111111011nn111111"));
static_assert(around<Assign, X_DT_p>("111111011nn111111"));
static_assert(around<Assign, X_CC_MC_n>("111111011nn111111"));
static_assert(around<Assign, X_CC_MC_x>("111111011nn111111"));
static_assert(around<Assign, X_CA_MA_x>("111111011nn111111"));
static_assert(around<Assign, X_CC_CA_x>("111111011nn111111"));
static_assert(around<Assign, X_MC_MA_n>("111111011nn111111"));
static_assert(around<Assign, X_MC_MA_x>("111111011nn111111"));
static_assert(around<Assign, X_all4_x>("111111011nn111111"));
static_assert(around<Assign, X_only_CC_n>("111111011nn111111"));
static_assert(around<Assign, X_only_CC_d>("111111011nn111111"));
static_assert(around<Assign, X_moveonly_d>("111111011nn111111"));
static_assert(around<Assign, X_moveonly_n>("111111011nn111111"));
static_assert(around<Assign, X_only_MC_d>("111111011nn111111"));
static_assert(around<Assign, X_only_MC_n>("111111011nn111111"));
static_assert(around<Assign, X_only_MA_n>("111111011nn111111"));
static_assert(around<Assign, X_CA_n>("00000000000010000"));
static_assert(around<Assign, X_CA_p>("00000000000010000"));
static_assert(around<Assign, X_CA_MA_n>("00000000000010000"));
static_assert(around<Assign, X_CC_CA_n>("00000000000010000"));
static_assert(around<Assign, X_all4_n>("00000000000010000"));
static_assert(around<Assign, X_only_CA_n>("00000000000010000"));
static_assert(around<Assign, X_pair>("00000000000010000"));
