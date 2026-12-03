// Module implementation unit for ../internal-var-init-once-run.cpp (WP-4143):
// must initialize its own internal-linkage variables once and must NOT
// re-initialize the interface unit's internal-linkage variables.
module ivi;

static int impl_s = bump();
namespace {
int impl_anon = bump();
}

int impl_touch() { return impl_s + impl_anon + fn_static_local(); }
