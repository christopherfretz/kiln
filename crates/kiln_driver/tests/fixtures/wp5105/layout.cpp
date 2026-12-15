#include "common.h"

// mode fixes the final width, even though naming Q records the missed read.
typedef Q Mode __attribute__((mode(DI)));
struct __attribute__((packed)) Packed { char c; Q q; };
typedef char Attr __attribute__((aligned(SIZE)));
using CxxAttr [[gnu::aligned(SIZE)]] = char;
struct __attribute__((aligned(SIZE))) Head { char c; };
struct Field { char c __attribute__((aligned(SIZE))); };
enum __attribute__((aligned(SIZE))) Enum : Q { v };
typedef int Ext __attribute__((ext_vector_type(sizeof(Q) / 4)));
typedef int Vec __attribute__((vector_size(alignof(Q))));
typedef char Align __attribute__((aligned(alignof(Q))));
struct BitField { unsigned long b : 8 * SIZE; } __attribute__((packed));
struct NoUnique { [[no_unique_address]] Q q; };
union Union { Q q; char a; };
struct AlignMember { alignas(Q) char c; };
typedef __typeof__(Q{}) TypeOf;
typedef _Atomic(Q) Atomic;
typedef char CxxTypedef [[gnu::aligned(SIZE)]];
struct CxxField { [[gnu::aligned(SIZE)]] char a; };

ROW(L01, 8, 8, sizeof(Mode));
ROW(L02, 9, 5, sizeof(Packed));
ROW(L03, 8, 4, alignof(Attr));
ROW(L04, 8, 4, alignof(CxxAttr));
ROW(L05, 8, 4, alignof(Head));
ROW(L06, 8, 4, alignof(Field));
ROW(L07, 8, 4, alignof(Enum));
ROW(L08, 8, 4, sizeof(Ext));
ROW(L09, 8, 4, sizeof(Vec));
ROW(L10, 8, 4, alignof(Align));
ROW(L11, 8, 4, sizeof(BitField));
ROW(L12, 8, 4, sizeof(NoUnique));
ROW(L13, 8, 4, sizeof(Union));
ROW(L14, 8, 4, alignof(AlignMember));
ROW(L15, 8, 4, sizeof(TypeOf));
ROW(L16, 8, 4, sizeof(Atomic));
ROW(L17, 8, 4, alignof(CxxTypedef));
ROW(L18, 8, 4, alignof(CxxField));
