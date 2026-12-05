// [meta.reflection.layout], [meta.reflection.define.aggregate], [dcl.type.splice],
// [meta.reflection.traits], [meta.reflection.substitute] (WP-4401, WP-4402):
// GNU aligned-typedef alignment propagates through data_member_spec /
// define_aggregate, type splices, type_of / return_type_of, alignment-preserving
// type transforms, and template_arguments_of / substitute, matching GCC 16.1.
//@ args: -freflection --gcc-toolchain=%{gcc_toolchain}
//@ skip(clang): clang does not implement P2996 reflection
//@ oracle: gcc
//@ expect: compile-ok
//@ strict-diags
#include <cstddef>
#include <meta>

using namespace std::meta;

typedef int A8 __attribute__((aligned(16)));
struct P32 { int a[8]; };
typedef P32 AP32 __attribute__((aligned(32)));
typedef int* APtr __attribute__((aligned(32)));
typedef A8* APtrA8 __attribute__((aligned(32)));
typedef int Arr32[2] __attribute__((aligned(32)));

A8 gx = 0;
const A8 gcx = 0;
A8& grx = gx;
A8* gp = &gx;
const A8* gcp = &gx;
A8* const gpc = &gx;
AP32 garr[2] = {};
alignas(32) int gy = 0;

struct HasMem {
  char c;
  A8 m;
  const A8 cm = 0;
};

A8 fn_aligned(A8 x, const A8& y);

template<info R> struct Hold {};
template<info R> using AliasHold = Hold<R>;
template<typename T> struct Box {};

consteval bool dms_throws(info ty, data_member_options opts) {
  try {
    (void)data_member_spec(ty, opts);
  } catch (const std::meta::exception&) {
    return true;
  }
  return false;
}

// -- WP-4402: type_of, return_type_of, parameters_of -------------------------
static_assert(alignment_of(type_of(^^gx)) == 16);
static_assert(alignment_of(type_of(object_of(^^gx))) == 16);
static_assert(alignment_of(type_of(reflect_object(gx))) == 16);
static_assert(alignment_of(type_of(^^gcx)) == 16);
static_assert(alignment_of(type_of(^^HasMem::m)) == 16);
static_assert(alignment_of(type_of(^^HasMem::cm)) == 16);
static_assert(alignment_of(type_of(^^gy)) == alignof(int));
static_assert(alignment_of(^^gy) == 32);
static_assert(alignment_of(return_type_of(^^fn_aligned)) == 16);
static_assert(alignment_of(type_of(parameters_of(^^fn_aligned)[0])) == 16);
static_assert(alignment_of(remove_reference(type_of(parameters_of(^^fn_aligned)[1]))) == 16);

// -- WP-4402: type transforms ------------------------------------------------
static_assert(alignment_of(remove_cv(^^const A8)) == 16);
static_assert(alignment_of(remove_const(^^const A8)) == 16);
static_assert(alignment_of(remove_volatile(^^volatile A8)) == 16);
static_assert(alignment_of(add_const(^^A8)) == 16);
static_assert(alignment_of(add_volatile(^^A8)) == 16);
static_assert(alignment_of(add_cv(^^A8)) == 16);
static_assert(remove_cv(^^const A8) == ^^int);
static_assert(add_const(^^A8) == ^^const int);

static_assert(alignment_of(^^A8&) == alignof(void*));
static_assert(alignment_of(remove_reference(^^A8&)) == 16);
static_assert(alignment_of(remove_reference(^^const A8&)) == 16);
static_assert(alignment_of(remove_reference(^^A8&&)) == 16);
static_assert(alignment_of(remove_cvref(^^const A8&)) == 16);
static_assert(alignment_of(remove_reference(type_of(^^grx))) == 16);
static_assert(alignment_of(remove_reference(add_lvalue_reference(^^A8))) == 16);
static_assert(alignment_of(remove_reference(add_rvalue_reference(^^A8))) == 16);
static_assert(alignment_of(decay(^^const A8&)) == 16);
static_assert(alignment_of(decay(^^AP32[2])) == alignof(void*));

static_assert(alignment_of(make_signed(^^A8)) == 16);
static_assert(alignment_of(make_unsigned(^^A8)) == alignof(unsigned));
static_assert(alignment_of(remove_extent(^^AP32[2])) == 32);
static_assert(alignment_of(remove_all_extents(^^AP32[2][3])) == 32);
static_assert(alignment_of(add_pointer(^^A8)) == alignof(void*));
static_assert(alignment_of(remove_pointer(^^A8*)) == 16);
static_assert(alignment_of(remove_pointer(^^const A8*)) == 16);
static_assert(alignment_of(remove_pointer(^^A8* const)) == 16);
static_assert(alignment_of(remove_pointer(type_of(^^gp))) == 16);
static_assert(alignment_of(remove_pointer(type_of(^^gcp))) == 16);
static_assert(alignment_of(remove_pointer(type_of(^^gpc))) == 16);
static_assert(alignment_of(remove_pointer(add_pointer(^^A8))) == 16);
static_assert(alignment_of(remove_pointer(add_pointer(^^const A8))) == 16);
static_assert(alignment_of(remove_pointer(add_pointer(^^A8&))) == 16);
static_assert(alignment_of(remove_pointer(^^A8**)) == alignof(void*));
static_assert(alignment_of(remove_pointer(remove_pointer(^^A8**))) == 16);
static_assert(alignment_of(remove_pointer(decay(^^AP32[2]))) == 32);
static_assert(alignment_of(remove_pointer(decay(type_of(^^garr)))) == 32);
static_assert(alignment_of(remove_pointer(decay(^^AP32 (&)[2]))) == 32);
static_assert(alignment_of(remove_pointer(remove_reference(^^A8*&))) == 16);
static_assert(alignment_of(remove_pointer(remove_reference(add_lvalue_reference(^^A8*)))) == 16);
static_assert(alignment_of(remove_pointer(remove_extent(^^A8*[2]))) == 16);
static_assert(alignment_of(remove_pointer(remove_pointer(decay(^^A8*[2])))) == 16);
static_assert(alignment_of(remove_extent(remove_pointer(^^AP32 (*)[2]))) == 32);
static_assert(alignment_of(remove_pointer(^^A8)) == 16);
static_assert(alignment_of(remove_reference(^^A8)) == 16);
static_assert(alignment_of(^^Arr32) == 32);
static_assert(alignment_of(remove_extent(^^Arr32)) == alignof(int));
static_assert(alignment_of(remove_all_extents(^^Arr32)) == alignof(int));
static_assert(alignment_of(remove_pointer(decay(^^Arr32))) == alignof(int));
static_assert(alignment_of(^^APtr) == 32);
static_assert(alignment_of(^^const APtr) == 32);
static_assert(alignment_of(remove_cv(^^const APtr)) == 32);
static_assert(alignment_of(remove_pointer(^^APtr)) == alignof(int));
static_assert(alignment_of(remove_pointer(^^APtr*)) == 32);
static_assert(alignment_of(remove_pointer(remove_pointer(^^APtr*))) == alignof(int));
static_assert(alignment_of(remove_pointer(add_pointer(^^APtr))) == 32);
static_assert(alignment_of(^^APtrA8) == 32);
static_assert(alignment_of(^^const APtrA8) == 32);
static_assert(alignment_of(remove_cv(^^const APtrA8)) == 32);
static_assert(alignment_of(remove_pointer(^^APtrA8)) == 16);
static_assert(alignment_of(remove_pointer(^^const APtrA8)) == 16);
static_assert(alignment_of(remove_pointer(^^APtrA8*)) == 32);
static_assert(alignment_of(remove_pointer(remove_pointer(^^APtrA8*))) == 16);

// -- WP-4402: type splices ---------------------------------------------------
static_assert(alignof(typename [: ^^A8 :]) == 16);
static_assert(alignof(typename [: ^^const A8 :]) == 16);
static_assert(alignof(typename [: dealias(^^A8) :]) == 16);
static_assert(alignof(typename [: remove_cv(^^const A8) :]) == 16);
static_assert(alignof(typename [: add_const(^^A8) :]) == 16);
static_assert(alignof(typename [: remove_reference(^^A8&) :]) == 16);
static_assert(alignof(typename [: remove_pointer(^^A8*) :]) == 16);
static_assert(alignof(typename [: remove_pointer(^^APtr*) :]) == 32);
static_assert(alignof(typename [: type_of(^^gx) :]) == 16);
static_assert(alignof(typename [: ^^A8& :]) == 16);
static_assert(alignment_of(remove_reference(^^typename [: ^^A8& :])) == 16);
static_assert(alignment_of(remove_pointer(^^typename [: ^^A8* :])) == 16);
static_assert(!is_type_alias(^^typename [: ^^const A8 :]));
static_assert(!is_type_alias(^^typename [: dealias(^^A8) :]));

struct SplicedStruct {
  char c;
  typename [: ^^const A8 :] a = 0;
};
static_assert(sizeof(SplicedStruct) == 32);
static_assert(alignof(SplicedStruct) == 16);
static_assert(offsetof(SplicedStruct, a) == 16);

struct SplicedRemPtr {
  char c;
  typename [: remove_pointer(^^A8*) :] a = 0;
};
static_assert(sizeof(SplicedRemPtr) == 32);
static_assert(alignof(SplicedRemPtr) == 16);
static_assert(offsetof(SplicedRemPtr, a) == 16);

struct SplicedRemPtrAPtr {
  char c;
  typename [: remove_pointer(^^APtr*) :] p = nullptr;
};
static_assert(sizeof(SplicedRemPtrAPtr) == 64);
static_assert(alignof(SplicedRemPtrAPtr) == 32);
static_assert(offsetof(SplicedRemPtrAPtr, p) == 32);

// -- WP-4402: template_arguments_of and substitute ---------------------------
constexpr info hold_a8_arg = template_arguments_of(^^Hold<^^A8>)[0];
constexpr info hold_ca8_arg = template_arguments_of(^^Hold<^^const A8>)[0];
constexpr info alias_hold_a8_arg = template_arguments_of(^^AliasHold<^^A8>)[0];
static_assert(hold_a8_arg == reflect_constant(^^A8));
static_assert(alignment_of(extract<info>(hold_a8_arg)) == 16);
static_assert(is_type_alias(extract<info>(hold_a8_arg)));
static_assert(alignment_of(extract<info>(hold_ca8_arg)) == 16);
static_assert(extract<info>(hold_ca8_arg) == ^^const int);
static_assert(alignment_of(extract<info>(alias_hold_a8_arg)) == 16);
static_assert(alignment_of(dealias(extract<info>(alias_hold_a8_arg))) == 16);
static_assert(alignment_of(template_arguments_of(^^Box<A8>)[0]) == alignof(int));

constexpr info subst_hold = substitute(^^Hold, {reflect_constant(^^const A8)});
static_assert(alignment_of(extract<info>(template_arguments_of(subst_hold)[0])) == 16);

// -- WP-4401: data_member_spec and define_aggregate --------------------------
constexpr info dms_a8 = data_member_spec(^^A8, {.name = "a"});
constexpr info dms_int = data_member_spec(^^int, {.name = "a"});
constexpr info dms_expl16 = data_member_spec(^^int, {.name = "a", .alignment = 16});
constexpr info dms_a8_32 = data_member_spec(^^A8, {.name = "a", .alignment = 32});
static_assert(dms_a8 == dms_int);
static_assert(dms_a8 != dms_expl16);
static_assert(alignment_of(dms_a8) == 16);
static_assert(alignment_of(type_of(dms_a8)) == 16);
static_assert(alignment_of(dms_int) == alignof(int));
static_assert(alignment_of(type_of(dms_int)) == alignof(int));
static_assert(alignment_of(dms_expl16) == 16);
static_assert(alignment_of(type_of(dms_expl16)) == alignof(int));
static_assert(alignment_of(dms_a8_32) == 32);
static_assert(alignment_of(type_of(dms_a8_32)) == 16);
static_assert(dms_throws(^^A8, {.name = "a", .alignment = 8}));
static_assert(dms_throws(^^const A8, {.name = "a", .alignment = 8}));
static_assert(!dms_throws(^^A8, {.name = "a", .alignment = 16}));
static_assert(!dms_throws(^^A8, {.name = "a", .alignment = 32}));
static_assert(!dms_throws(^^A8, {.name = "a", .bit_width = 4}));
constexpr info dms_a8_ptr = data_member_spec(^^A8*, {.name = "p"});
constexpr info dms_aptra8 = data_member_spec(^^APtrA8, {.name = "q"});
static_assert(alignment_of(dms_a8_ptr) == alignof(void*));
static_assert(alignment_of(remove_pointer(type_of(dms_a8_ptr))) == 16);
static_assert(!dms_throws(^^A8*, {.name = "p", .alignment = alignof(void*)}));
static_assert(alignment_of(dms_aptra8) == 32);
static_assert(alignment_of(type_of(dms_aptra8)) == 32);
static_assert(alignment_of(remove_pointer(type_of(dms_aptra8))) == 16);
static_assert(dms_throws(^^APtrA8, {.name = "q", .alignment = 16}));
static_assert(!dms_throws(^^APtrA8, {.name = "q", .alignment = 32}));

struct AggDirect;
struct AggCharThenA8;
struct AggConstA8;
struct AggDecltype;
struct AggRemovedCv;
struct AggRemovedPtr;
struct AggTypeOfVar;
struct AggTypeOfMem;
struct AggTemplateArg;
struct AggExplicit32;
struct AggRef;
consteval {
  define_aggregate(^^AggDirect, {data_member_spec(^^A8, {.name = "a"})});
  define_aggregate(^^AggCharThenA8, {
      data_member_spec(^^char, {.name = "c"}),
      data_member_spec(^^A8, {.name = "a"}),
  });
  define_aggregate(^^AggConstA8, {
      data_member_spec(^^char, {.name = "c"}),
      data_member_spec(^^const A8, {.name = "a"}),
  });
  define_aggregate(^^AggDecltype, {
      data_member_spec(^^char, {.name = "c"}),
      data_member_spec(^^decltype(gx), {.name = "a"}),
  });
  define_aggregate(^^AggRemovedCv, {
      data_member_spec(^^char, {.name = "c"}),
      data_member_spec(remove_cv(^^const A8), {.name = "a"}),
  });
  define_aggregate(^^AggRemovedPtr, {
      data_member_spec(^^char, {.name = "c"}),
      data_member_spec(remove_pointer(^^A8*), {.name = "a"}),
  });
  define_aggregate(^^AggTypeOfVar, {
      data_member_spec(^^char, {.name = "c"}),
      data_member_spec(type_of(^^gx), {.name = "a"}),
  });
  define_aggregate(^^AggTypeOfMem, {
      data_member_spec(^^char, {.name = "c"}),
      data_member_spec(type_of(^^HasMem::m), {.name = "a"}),
  });
  define_aggregate(^^AggTemplateArg, {
      data_member_spec(^^char, {.name = "c"}),
      data_member_spec(extract<info>(template_arguments_of(^^Hold<^^const A8>)[0]), {.name = "a"}),
  });
  define_aggregate(^^AggExplicit32, {
      data_member_spec(^^char, {.name = "c"}),
      data_member_spec(^^A8, {.name = "a", .alignment = 32}),
  });
  define_aggregate(^^AggRef, {
      data_member_spec(^^A8&, {.name = "r"}),
  });
}

static_assert(sizeof(AggDirect) == 16 && alignof(AggDirect) == 16);
static_assert(alignment_of(^^AggDirect::a) == 16);
static_assert(alignment_of(type_of(^^AggDirect::a)) == 16);

static_assert(sizeof(AggCharThenA8) == 32 && alignof(AggCharThenA8) == 16);
static_assert(offsetof(AggCharThenA8, a) == 16);
static_assert(offset_of(^^AggCharThenA8::a).bytes == 16);

static_assert(sizeof(AggConstA8) == 32 && alignof(AggConstA8) == 16);
static_assert(offsetof(AggConstA8, a) == 16);

static_assert(sizeof(AggDecltype) == 32 && alignof(AggDecltype) == 16);
static_assert(offsetof(AggDecltype, a) == 16);

static_assert(sizeof(AggRemovedCv) == 32 && alignof(AggRemovedCv) == 16);
static_assert(offsetof(AggRemovedCv, a) == 16);

static_assert(sizeof(AggRemovedPtr) == 32 && alignof(AggRemovedPtr) == 16);
static_assert(offsetof(AggRemovedPtr, a) == 16);
static_assert(offset_of(^^AggRemovedPtr::a).bytes == 16);

static_assert(sizeof(AggTypeOfVar) == 32 && alignof(AggTypeOfVar) == 16);
static_assert(offsetof(AggTypeOfVar, a) == 16);

static_assert(sizeof(AggTypeOfMem) == 32 && alignof(AggTypeOfMem) == 16);
static_assert(offsetof(AggTypeOfMem, a) == 16);

static_assert(sizeof(AggTemplateArg) == 32 && alignof(AggTemplateArg) == 16);
static_assert(offsetof(AggTemplateArg, a) == 16);

static_assert(sizeof(AggExplicit32) == 64 && alignof(AggExplicit32) == 32);
static_assert(offsetof(AggExplicit32, a) == 32);
static_assert(alignment_of(^^AggExplicit32::a) == 32);
static_assert(alignment_of(type_of(^^AggExplicit32::a)) == 16);

static_assert(sizeof(AggRef) == sizeof(void*) && alignof(AggRef) == alignof(void*));
static_assert(alignment_of(^^AggRef::r) == alignof(void*));
static_assert(alignment_of(remove_reference(type_of(^^AggRef::r))) == 16);
