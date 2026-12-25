// [EXT] C23 6.7.3.3: an `aligned` attribute on a redeclaration of an
// enumeration before its definition counts for `alignof` as for a structure
// with a member of the type; `alignof` was 1 (WP-6345).
//@ std: c23
//@ skip(gcc): ignores an attribute after the first declaration
enum E : char;
enum __attribute__((aligned(4))) E : char;
enum E : char { A };
struct Holder { char c; enum E e; };
static_assert(alignof(enum E) == 4 && _Alignof(enum E) == 4);
static_assert(sizeof(struct Holder) == 8 && alignof(struct Holder) == 4);
