// Audit of integral constant expression and converted constant expression
// sites with class-type operands: _BitInt, alignas, static_assert, switch/case,
// bit-field width, non-type template arguments, enumerators, and GNU/Clang
// vector size attributes.
//@ std: c++20
//@ args: -ferror-limit=0
//@ expect: compile-fail
//@ strict-diags
//@ diag: 73:9 error "ambiguous conversion from type 'Amb' to an integral or unscoped enumeration type"
//@ diag: 60:13 note "conversion to integral type 'int' declared here"
//@ diag: 61:13 note "conversion to integral type 'long' declared here"
//@ diag: 74:9 error "integral constant expression requires explicit conversion from 'Exp' to 'int'"
//@ diag: 63:33 note "conversion to integral type 'int' declared here"
//@ diag: 75:9 error "integral constant expression must have integral or unscoped enumeration type, not 'Empty'"
//@ diag: 76:9 error "integral constant expression has incomplete class type 'Inc'"
//@ diag: 65:8 note "forward declaration of 'Inc'"
//@ diag: 80:9 error "ambiguous conversion from type 'Amb' to an integral or unscoped enumeration type"
//@ diag: 60:13 note "conversion to integral type 'int' declared here"
//@ diag: 61:13 note "conversion to integral type 'long' declared here"
//@ diag: 81:9 error "integral constant expression requires explicit conversion from 'Exp' to 'int'"
//@ diag: 63:33 note "conversion to integral type 'int' declared here"
//@ diag: 82:9 error "integral constant expression has incomplete class type 'Inc'"
//@ diag: 65:8 note "forward declaration of 'Inc'"
//@ diag: 83:1 error "requested alignment is not a power of 2"
//@ diag: 88:16 error "ambiguous conversion from type 'Amb' to an integral or unscoped enumeration type"
//@ diag: 60:13 note "conversion to integral type 'int' declared here"
//@ diag: 61:13 note "conversion to integral type 'long' declared here"
//@ diag: 89:16 error "integral constant expression requires explicit conversion from 'Exp' to 'int'"
//@ diag: 63:33 note "conversion to integral type 'int' declared here"
//@ diag: 90:18 error "integral constant expression must have integral or unscoped enumeration type, not 'Empty'"
//@ diag: 91:16 error "integral constant expression has incomplete class type 'Inc'"
//@ diag: 65:8 note "forward declaration of 'Inc'"
//@ diag: 92:7 error "bit-field 'bf_neg' has negative width (-1)"
//@ diag: 98:12 error "ambiguous conversion from type 'Amb' to an integral or unscoped enumeration type"
//@ diag: 60:13 note "conversion to integral type 'int' declared here"
//@ diag: 61:13 note "conversion to integral type 'long' declared here"
//@ diag: 99:12 error "integral constant expression requires explicit conversion from 'Exp' to 'int'"
//@ diag: 63:33 note "conversion to integral type 'int' declared here"
//@ diag: 100:14 error "integral constant expression must have integral or unscoped enumeration type, not 'Empty'"
//@ diag: 101:12 error "integral constant expression has incomplete class type 'Inc'"
//@ diag: 65:8 note "forward declaration of 'Inc'"
//@ diag: 107:12 error "conversion from 'Amb' to 'unsigned int' is ambiguous"
//@ diag: 60:13 note "candidate function"
//@ diag: 61:13 note "candidate function"
//@ diag: 108:12 error "value of type 'Exp' is not implicitly convertible to 'unsigned int'"
//@ diag: 109:14 error "value of type 'Empty' is not implicitly convertible to 'unsigned int'"
//@ diag: 110:12 error "conversion from 'Dbl' to 'unsigned int' is not allowed in a converted constant expression"
//@ diag: 111:12 error "no viable conversion from 'Ptr' to 'unsigned int'"
//@ diag: 68:24 note "candidate function"
//@ diag: 112:12 error "enumerator value evaluates to -1, which cannot be narrowed to type 'unsigned int'"
//@ diag: 122:10 error "case value evaluates to -1, which cannot be narrowed to type 'unsigned int'"
//@ diag: 129:32 error "vector_size attribute requires an integer constant"
//@ diag: 130:32 error "ext_vector_type attribute requires an integer constant"
struct CI4 { constexpr operator int() const { return 4; } };
struct CI8 { constexpr operator int() const { return 8; } };
struct CI16 { constexpr operator int() const { return 16; } };
struct B { constexpr operator bool() const { return true; } };
struct EB { explicit constexpr operator bool() const { return true; } };
struct Amb {
  constexpr operator int() const { return 8; }
  constexpr operator long() const { return 8; }
};
struct Exp { explicit constexpr operator int() const { return 8; } };
struct Empty {};
struct Inc;
extern Inc inc;
struct Dbl { constexpr operator double() const { return 8.0; } };
struct Ptr { constexpr operator int*() const { return nullptr; } };
struct Neg { constexpr operator int() const { return -1; } };

// _BitInt(N)
_BitInt(CI8{}) bi_ok;
_BitInt(Amb{}) bi_amb;
_BitInt(Exp{}) bi_exp;
_BitInt(Empty{}) bi_empty;
_BitInt(inc) bi_inc;

// alignas(N)
alignas(CI8{}) int al_ok;
alignas(Amb{}) int al_amb;
alignas(Exp{}) int al_exp;
alignas(inc) int al_inc;
alignas(Neg{}) int al_neg;

// bit-field width
struct BF {
  int bf_ok : CI4{};
  int bf_amb : Amb{};
  int bf_exp : Exp{};
  int bf_empty : Empty{};
  int bf_inc : inc;
  int bf_neg : Neg{};
};

// enumerator without fixed underlying type (ICE)
enum EU {
  eu_ok = CI4{},
  eu_amb = Amb{},
  eu_exp = Exp{},
  eu_empty = Empty{},
  eu_inc = inc,
};

// enumerator with fixed underlying type (CCE)
enum EF : unsigned {
  ef_ok = CI4{},
  ef_amb = Amb{},
  ef_exp = Exp{},
  ef_empty = Empty{},
  ef_dbl = Dbl{},
  ef_ptr = Ptr{},
  ef_neg = Neg{},
};

// static_assert, switch/case, non-type template argument
static_assert(B{});
static_assert(EB{});
void sw(unsigned u) {
  switch (CI4{}) { case CI4{}: break; }
  switch (u) {
    case CI4{}: break;
    case Neg{}: break;
  }
}
template <int N> struct TT { static constexpr int v = N; };
static_assert(TT<CI4{}>::v == 4);

// vector_size / ext_vector_type reject class types (matching clang 19)
typedef int V16 __attribute__((vector_size(CI16{})));
typedef int EV4 __attribute__((ext_vector_type(CI4{})));
