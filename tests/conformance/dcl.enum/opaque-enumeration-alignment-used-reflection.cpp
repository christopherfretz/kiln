// -Wenum-alignment-changed: `std::meta::alignment_of` of an opaque
// enumeration, and `size_of`, `bit_size_of` and `alignment_of` of a class
// that holds one, use its alignment; `size_of` of the enumeration does not.
//@ std: c++26
//@ args: -freflection -I tests/support
//@ skip(clang): kiln's own warning
//@ strict-diags
//@ diag: 35:34 warning "definition of 'Align' changes its alignment from 1 to 8 after that alignment, or the layout of a class with a member of the type, was used"
//@ diag: 20:6 note "previous declaration is here"
//@ diag: 36:34 warning "definition of 'Size' changes its alignment from 1 to 8 after that alignment, or the layout of a class with a member of the type, was used"
//@ diag: 22:6 note "previous declaration is here"
//@ diag: 37:34 warning "definition of 'Bits' changes its alignment from 1 to 8 after that alignment, or the layout of a class with a member of the type, was used"
//@ diag: 25:6 note "previous declaration is here"
//@ diag: 38:34 warning "definition of 'OfClass' changes its alignment from 1 to 8 after that alignment, or the layout of a class with a member of the type, was used"
//@ diag: 28:6 note "previous declaration is here"
#include "kiln_meta.h"



enum Align : char;
constexpr auto align = std::meta::alignment_of(^^Align);
enum Size : char;
struct HoldsSize { char c; Size e; };
constexpr auto size = std::meta::size_of(^^HoldsSize);
enum Bits : char;
struct HoldsBits { char c; Bits e; };
constexpr auto bits = std::meta::bit_size_of(^^HoldsBits);
enum OfClass : char;
struct HoldsClass { char c; OfClass e; };
constexpr auto of_class = std::meta::alignment_of(^^HoldsClass);
enum Silent : char;
constexpr auto silent = std::meta::size_of(^^Silent) + std::meta::bit_size_of(^^Silent[3]);
static_assert(align == 1 && size == 2 && bits == 16 && of_class == 1 && silent == 25);

enum __attribute__((aligned(8))) Align : char { A };
enum __attribute__((aligned(8))) Size : char { B };
enum __attribute__((aligned(8))) Bits : char { C };
enum __attribute__((aligned(8))) OfClass : char { D };
enum __attribute__((aligned(8))) Silent : char { E };
static_assert(std::meta::alignment_of(^^Align) == 8 && std::meta::size_of(^^Align) == 1);
