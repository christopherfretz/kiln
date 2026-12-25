// -Wenum-alignment-changed is silent for an `alignof` of an opaque enumeration
// that takes the alignment of the definition, because nothing asked for it
// before. When something did, the operand keeps the opaque declaration's.
//@ std: c++20
//@ skip(clang): kiln's own warning
//@ strict-diags
//@ diag: 19:34 warning "definition of 'Asked' changes its alignment from 1 to 8 after that alignment, or the layout of a class with a member of the type, was used"
//@ diag: 16:6 note "previous declaration is here"

enum Deferred : char;
inline unsigned long function() { return alignof(Deferred); }
unsigned long argument(unsigned long n = alignof(Deferred)) { return n; }
struct Member { unsigned long n = alignof(Deferred); };
template <int N = alignof(Deferred)> struct Size { char bytes[N]; };
enum __attribute__((aligned(8))) Deferred : char { A };
enum Asked : char;
inline unsigned long asked() { return alignof(Asked); }
constexpr int constant = alignof(Asked);
enum __attribute__((aligned(8))) Asked : char { B };
static_assert(sizeof(Size<>) == 8 && constant == 1);
