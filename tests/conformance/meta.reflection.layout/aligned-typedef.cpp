// [meta.reflection.layout]: alignment_of measures the alignment requested
// by the reflected type, including GNU aligned typedefs under cv and
// decltype. The reflected type's ordinary identity is unchanged.
//@ args: -freflection -I tests/support
//@ skip(clang): clang does not implement P2996 reflection
//@ expect: compile-ok
//@ strict-diags
//@ oracle: gcc
#ifdef __KILN__
#include "kiln_meta.h"
namespace std::meta {
consteval bool is_type_alias(info);
consteval info dealias(info);
}
#else
#include <meta>
#endif
using namespace std::meta;

typedef int A8 [[gnu::aligned(16)]];
using Nested = A8;
A8 x;
const A8 y = 0;
const Nested z = 0;

static_assert(alignment_of(^^const A8) == 16);
static_assert(alignment_of(^^decltype(x)) == 16);
static_assert(alignment_of(^^decltype(y)) == 16);
static_assert(alignment_of(^^decltype(z)) == 16);
static_assert(alignment_of(^^Nested) == 16);
static_assert(alignment_of(^^int) == alignof(int));
static_assert(size_of(^^decltype(x)) == sizeof(int));
static_assert(^^const A8 == ^^const int);
static_assert(^^decltype(x) == ^^int);
static_assert(!is_type_alias(^^decltype(x)) && !is_type_alias(^^const A8));

constexpr info saved = ^^const A8;
constexpr info copied = saved;
consteval info pass(info r) { return r; }
struct Box { info value; };
constexpr Box box{^^decltype(x)};

static_assert(alignment_of(copied) == 16);
static_assert(alignment_of(pass(box.value)) == 16);
static_assert(alignment_of(dealias(copied)) == 16);
static_assert(alignment_of(dealias(^^A8)) == 16);
static_assert(alignment_of(^^const int) == alignof(int));
static_assert(copied == (^^const int) && box.value == (^^int));

template<info R> struct Hold {
  static constexpr auto alignment = alignment_of(R);
};
template<Box R> struct HoldBox {
  static constexpr auto alignment = alignment_of(R.value);
};
static_assert(Hold<saved>::alignment == 16);
static_assert(__is_same(Hold<saved>, Hold<^^const int>));
static_assert(HoldBox<box>::alignment == 16);
static_assert(__is_same(HoldBox<box>, HoldBox<Box{^^int}>));

template<info R> struct PlainFirst {
  static constexpr auto alignment = alignment_of(R);
};
static_assert(Hold<^^const int>::alignment == 16);
static_assert(PlainFirst<^^const int>::alignment == alignof(int));
static_assert(PlainFirst<saved>::alignment == alignof(int));

// An info value's layout survives extraction without changing the identity
// of its constant reflection.
constexpr info aligned_constant = reflect_constant(saved);
constexpr info plain_constant = reflect_constant(^^const int);
static_assert(aligned_constant == plain_constant);
static_assert(alignment_of(extract<info>(aligned_constant)) == 16);
static_assert(alignment_of(extract<info>(plain_constant)) == alignof(int));

typedef int A32 [[gnu::aligned(32)]];
struct Pair { info first; info second; };
constexpr info aligned_pair = reflect_constant(Pair{^^const A8, ^^const A32});
constexpr info plain_pair = reflect_constant(Pair{^^const int, ^^const int});
static_assert(aligned_pair == plain_pair);
static_assert(alignment_of(extract<Pair>(aligned_pair).first) == 16);
static_assert(alignment_of(extract<Pair>(aligned_pair).second) == 32);
static_assert(alignment_of(extract<Pair>(plain_pair).first) == 16);
static_assert(alignment_of(extract<Pair>(plain_pair).second) == 32);
