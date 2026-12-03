// Interface partition for ../internal-var-init-partitions-run.cpp (WP-4143).
export module ivp:part;

int p_count = 0;
int p_bump() { return ++p_count; }

static int part_s = p_bump();
namespace {
int part_a = p_bump();
}
static const int part_sc = p_bump();

export int part_count() { return p_count; }
export int part_sum() { return part_s + part_a + part_sc; }
