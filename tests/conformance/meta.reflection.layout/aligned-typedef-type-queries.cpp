//@ args: -freflection --gcc-toolchain=%{gcc_toolchain}
//@ skip(clang): clang does not implement P2996 reflection
//@ oracle: gcc
//@ expect: compile-ok
//@ strict-diags
#include <meta>

using namespace std::meta;
typedef int Aligned [[gnu::aligned(16)]];
typedef const volatile int AlignedCV [[gnu::aligned(16)]];
Aligned value;
struct Member { Aligned field; };
Aligned produce();

static_assert(^^Aligned != ^^int);
static_assert(type_of(^^value) == ^^int);
static_assert(alignment_of(type_of(^^value)) == 16);
static_assert(alignment_of(type_of(^^Member::field)) == 16);
static_assert(alignment_of(return_type_of(^^produce)) == 16);
static_assert(alignment_of(remove_cv(^^const Aligned)) == 16);
static_assert(alignment_of(add_const(^^Aligned)) == 16);
static_assert(add_const(^^Aligned) == ^^const int);
static_assert(alignment_of(remove_reference(^^Aligned&)) == 16);
static_assert(alignment_of(remove_pointer(^^Aligned*)) == 16);
static_assert(remove_cv(^^AlignedCV) == ^^int);
static_assert(alignment_of(remove_cv(^^AlignedCV)) == 16);
static_assert(alignment_of(remove_const(^^AlignedCV)) == 16);
static_assert(alignment_of(remove_volatile(^^AlignedCV)) == 16);
static_assert(alignment_of(remove_cvref(^^AlignedCV&)) == 16);
static_assert(alignment_of(return_type_of(^^Aligned())) == 16);

struct Block { int slots[4]; };
typedef Block AlignedBlock [[gnu::aligned(16)]];
static_assert(alignment_of(remove_extent(^^const AlignedBlock[2])) == 16);
static_assert(alignment_of(remove_all_extents(^^AlignedBlock[2][2])) == 16);
static_assert(alignment_of(remove_pointer(decay(^^AlignedBlock[2]))) == 16);
typedef unsigned AlignedUnsigned [[gnu::aligned(16)]];
static_assert(alignment_of(make_unsigned(^^AlignedUnsigned)) == 16);
static_assert(alignment_of(make_signed(^^AlignedUnsigned)) == alignof(int));
typedef int AlignedArray[4] __attribute__((aligned(16)));
const AlignedArray qualified_array{};
using ConstArray = const AlignedArray;
static_assert(alignment_of(type_of(^^qualified_array)) == alignof(int));
static_assert(alignment_of(dealias(^^ConstArray)) == alignof(int));

using Spliced = typename [: ^^const Aligned :];
constexpr info stored = type_of(^^value);
using FrozenSplice = typename [: stored :];
static_assert(alignof(Spliced) == 16 && alignof(FrozenSplice) == 16);

template<info> struct Hold {};
constexpr info argument = template_arguments_of(^^Hold<^^const Aligned>)[0];
static_assert(argument == reflect_constant(^^const int));
static_assert(alignment_of(extract<info>(argument)) == 16);

struct Direct;
struct Qualified;
struct Deduced;
consteval {
  define_aggregate(^^Direct, {data_member_spec(^^Aligned, {.name = "field"}),
                              data_member_spec(^^char, {.name = "tail"})});
  define_aggregate(^^Qualified, {data_member_spec(^^const Aligned, {.name = "field"}),
                                 data_member_spec(^^char, {.name = "tail"})});
  define_aggregate(^^Deduced, {data_member_spec(^^decltype(value), {.name = "field"}),
                               data_member_spec(^^char, {.name = "tail"})});
}
static_assert(sizeof(Direct) == 16 && alignof(Direct) == 16);
static_assert(sizeof(Qualified) == 16 && alignof(Qualified) == 16);
static_assert(sizeof(Deduced) == 16 && alignof(Deduced) == 16);
