#include "common.h"

// Read only complete declarations adjacent to missed ones.
typedef long Number;
typedef Number Twice;
typedef char Buffer[8];
typedef int Vector __attribute__((vector_size(8)));
typedef int Ext __attribute__((ext_vector_type(2)));
typedef long Aligned __attribute__((aligned(16)));
using Alias = Number;
struct Member { using Type = Number; };
template<class> struct MemberT { using Type = Number; };
template<class> using AliasT = Number;
namespace N { using Imported = Number; }
using N::Imported;
struct Packed { char c; Number n __attribute__((packed)); };
struct alignas(Number) Head { char c; };
struct alignas(Missed) Dirty { char c; };
struct Neighbour { Number member; };
enum Good : Number { good };
enum GoodCopy : __underlying_type(Good) { copy };
enum Opaque : Number;
struct Inner { Good g; };
struct Outer { Inner i; };
struct Pair { Good g[2]; };
extern Number var;
Number function();
constexpr auto deduced() { return +good; }
constexpr auto automatic = +good;
alignas(Number) char standard_var;
int gnu_var __attribute__((aligned(8)));
struct AlignedMember { alignas(Number) char member; };
union Union { Number n; char c; };
using TypeOf = __typeof__(Number{});
typedef _Atomic(Number) Atomic;
typedef _BitInt(64) Bits;
struct Ref { Q *p; };
struct FnRef { void (*call)(Q); };

ROW(C01, 8, 8, sizeof(Twice));
ROW(C02, 8, 8, sizeof(Buffer));
ROW(C03, 8, 8, sizeof(Vector));
ROW(C04, 8, 8, sizeof(Ext));
ROW(C05, 16, 16, alignof(Aligned));
ROW(C06, 8, 8, sizeof(Alias));
ROW(C07, 8, 8, sizeof(Member::Type));
ROW(C08, 8, 8, sizeof(MemberT<int>::Type));
ROW(C09, 8, 8, sizeof(AliasT<int>));
ROW(C10, 8, 8, sizeof(Imported));
ROW(C11, 9, 9, sizeof(Packed));
ROW(C12, 8, 8, alignof(Head));
ROW(C13, 8, 8, sizeof(Neighbour));
ROW(C14, 8, 8, sizeof(__underlying_type(Good)));
ROW(C15, 8, 8, sizeof(+good));
ROW(C16, 8, 8, sizeof(good + 0));
ROW(C17, 1, 1, __is_same(__underlying_type(Good), long));
ROW(C18, 8, 8, sizeof(GoodCopy));
ROW(C19, 8, 8, sizeof(Opaque));
ROW(C20, 8, 8, sizeof(Inner));
ROW(C21, 8, 8, sizeof(Outer));
ROW(C22, 16, 16, sizeof(Pair));
ROW(C23, 8, 8, sizeof(var));
ROW(C24, 8, 8, sizeof(function()));
ROW(C25, 8, 8, sizeof(deduced()));
ROW(C26, 8, 8, sizeof(automatic));
ROW(C27, 8, 8, __alignof__(standard_var));
ROW(C28, 8, 8, __alignof__(gnu_var));
ROW(C29, 8, 8, alignof(AlignedMember));
ROW(C30, 8, 8, sizeof(Union));
ROW(C31, 8, 8, sizeof(TypeOf));
ROW(C32, 8, 8, sizeof(Atomic));
ROW(C33, 8, 8, sizeof(Bits));
ROW(C34, 8, 8, sizeof(typename MemberT<Test>::Type));
ROW(C35, 8, 8, sizeof(AliasT<Test>));

// Rule T charges naming the missed alias even behind an indirection.
ROW(C36, 8, 8, sizeof(Q *));
ROW(C37, 8, 8, sizeof(void (*)(Q)));
ROW(C38, 8, 8, sizeof(Ref));
ROW(C39, 8, 8, sizeof(FnRef));

// Distinct canonical arguments produce distinct keys. Neither specialization
// reads the missed declaration inside its own substitution.
template<class T> using K01 = Result<sizeof(T)>;
template<class T> using K02 = Result<alignof(T)>;
static_assert(K01<Q>::value == EXPECT(8, 4));
static_assert(K02<Q>::value == EXPECT(8, 4));
