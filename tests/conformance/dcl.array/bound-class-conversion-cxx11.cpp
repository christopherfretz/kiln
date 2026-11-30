// C++11 [dcl.array]/1: an array declarator bound of class type is contextually
// implicitly converted to an integral or unscoped enumeration type.
//@ std: c++11
//@ expect: compile-fail
//@ strict-diags
//@ diag: 30:13 error "ambiguous conversion from type 'Amb' to an integral or unscoped enumeration type"
//@ diag: 20:13 note "conversion to integral type 'int' declared here"
//@ diag: 21:13 note "conversion to integral type 'long' declared here"
//@ diag: 31:13 error "integral constant expression requires explicit conversion from 'Exp' to 'int'"
//@ diag: 23:33 note "conversion to integral type 'int' declared here"
//@ diag: 32:15 error "size of array has non-integer type 'Empty'"
//@ diag: 33:13 error "integral constant expression has incomplete class type 'Inc'"
//@ diag: 25:8 note "forward declaration of 'Inc'"
//@ diag: 34:13 error "'bad_neg' declared as an array with a negative size"
//@ diag: 35:28 warning "variable length arrays in C++ are a Clang extension"
//@ diag: 35:28 note "non-constexpr function 'operator int' cannot be used in a constant expression"
//@ diag: 28:16 note "declared here"
struct CI { constexpr operator int() const { return 2; } };
struct Amb {
  constexpr operator int() const { return 2; }
  constexpr operator long() const { return 2; }
};
struct Exp { explicit constexpr operator int() const { return 2; } };
struct Empty {};
struct Inc;
extern Inc inc;
struct Neg { constexpr operator int() const { return -1; } };
struct RunCI { operator int() const; };

int bad_amb[Amb{}];
int bad_exp[Exp{}];
int bad_empty[Empty{}];
int bad_inc[inc];
int bad_neg[Neg{}];
void fvla(RunCI n) { int a[n]; (void)a; }

int ok[CI{}];
static_assert(sizeof(ok) == 2 * sizeof(int), "");
