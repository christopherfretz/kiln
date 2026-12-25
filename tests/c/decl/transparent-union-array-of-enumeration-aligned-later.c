// GNU transparent_union with an array of an enumeration written before the
// definition that raises the alignment to 8: the array is 3 bytes, the size of
// `Three`, so `Same` is transparent and takes a `Three`; `Other` is not (WP-6345).
//@ std: c23
//@ skip(gcc): ignores the attribute of the definition
//@ expect: compile-ok
//@ strict-diags
//@ diag: 15:27 warning "size of field 'b' (64 bits) does not match the size of the first field"
//@ diag: 15:19 note "size of first field is 24 bits"
enum E : char;
typedef enum E A[3];
typedef struct { char c[3]; } Three;
enum __attribute__((aligned(8))) E : char { X };
typedef union { A a; Three b; } __attribute__((transparent_union)) Same;
typedef union { A a; long b; } __attribute__((transparent_union)) Other;
void same(Same);
void pass(Three t) { same(t); }
