// Implementation partition for ../internal-var-init-partitions-run.cpp (WP-4143).
module ivp:impl;
import :part;

static int impl_part_s = p_bump();
namespace {
int impl_part_a = p_bump();
}

int impl_part_sum() { return impl_part_s + impl_part_a; }
