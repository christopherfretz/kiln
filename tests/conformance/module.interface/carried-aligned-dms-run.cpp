// [meta.reflection.define.aggregate], [module.interface] (WP-4401, WP-4402):
// Importing exported `data_member_spec` descriptions and pointer reflections
// over GNU aligned typedefs preserves alignment across both kind-1 and kind-2
// module files (`--bmi-kind 1|2`), and `define_aggregate` in the importer lays
// out the injected members with the same size, alignment, and offsets as
// GCC 16.1. (Reflection units with a global module fragment do not emit a
// declaration image.)
//@ expect: run
//@ std: c++26
//@ args: -freflection -I tests/support
//@ skip(clang): clang does not implement P2996 reflection
//@ oracle: none
//@ module: carried_aligned_dms=Inputs/carried_aligned_dms.cppm
//@ stdout: 96 32 16 32 48 64
#include "kiln_meta.h"
namespace std::meta {
consteval info remove_pointer(info);
}
import carried_aligned_dms;

extern "C" int printf(const char*, ...);

using std::meta::alignment_of;
using std::meta::data_member_spec;
using std::meta::define_aggregate;
using std::meta::offset_of;
using std::meta::remove_pointer;
using std::meta::type_of;

static_assert(alignment_of(dms_a8) == 16);
static_assert(alignment_of(dms_const_a8) == 16);
static_assert(alignment_of(dms_remptr_a8) == 16);
static_assert(alignment_of(dms_aptra8) == 32);
static_assert(alignment_of(remove_pointer(type_of(dms_aptra8))) == 16);
static_assert(alignment_of(refl_a8_ptr) == alignof(void*));
static_assert(alignment_of(remove_pointer(refl_a8_ptr)) == 16);
static_assert(alignment_of(refl_const_aptra8) == 32);
static_assert(alignment_of(remove_pointer(refl_const_aptra8)) == 16);

struct ImportedAgg;
consteval {
  define_aggregate(^^ImportedAgg, {
      data_member_spec(^^char, {.name = "tag"}),
      dms_a8,
      dms_const_a8,
      dms_remptr_a8,
      dms_aptra8,
  });
}

static_assert(sizeof(ImportedAgg) == 96);
static_assert(alignof(ImportedAgg) == 32);
static_assert(offset_of(^^ImportedAgg::a).bytes == 16);
static_assert(offset_of(^^ImportedAgg::b).bytes == 32);
static_assert(offset_of(^^ImportedAgg::c).bytes == 48);
static_assert(offset_of(^^ImportedAgg::p).bytes == 64);

int main() {
  printf("%zu %zu %zu %zu %zu %zu\n",
         sizeof(ImportedAgg),
         alignof(ImportedAgg),
         __builtin_offsetof(ImportedAgg, a),
         __builtin_offsetof(ImportedAgg, b),
         __builtin_offsetof(ImportedAgg, c),
         __builtin_offsetof(ImportedAgg, p));
  return 0;
}
