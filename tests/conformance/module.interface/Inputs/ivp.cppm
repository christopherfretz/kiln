// Primary interface for ../internal-var-init-partitions-run.cpp (WP-4143).
export module ivp;
export import :part;
import :impl;

static int prim_s = p_bump();
namespace {
int prim_a = p_bump();
}

export int all_count() { return part_count(); }
