#define PACKED __attribute__((packed))
#define ALIGNED(n) __attribute__((aligned(n)))
#define CHECK(type, size, align) \
  static_assert(sizeof(type) == size && alignof(type) == align)

// `packed` on a friend declaration after a plain one, the definition in the
// same class or block. clang 22 / 19 and g++ 13 / 14 / 16.1: 5, 1.
struct MemberIn {
  struct S;
  friend struct PACKED S;
  struct S { char c; int i; };
};
CHECK(MemberIn::S, 5, 1);
struct MemberTemplateIn {
  template <class T> struct S;
  template <class T> friend struct PACKED S;
  template <class T> struct S { char c; T i; };
};
CHECK(MemberTemplateIn::S<int>, 5, 1);
inline auto local() {
  struct S;
  struct F { friend struct PACKED S; };
  struct S { char c; int i; };
  return S();
}
CHECK(decltype(local()), 5, 1);
// A plain redeclaration in the class after the friend: 5, 1 in all of them.
struct Redeclared {
  template <class T> struct S;
  template <class T> friend struct PACKED S;
  template <class T> struct S;
};
template <class T> struct Redeclared::S { char c; T i; };
CHECK(Redeclared::S<int>, 5, 1);

// Attributes of different kinds on a declaration and a friend, and on two
// friends, all count. clang and g++: 64, 64, `i` at 1.
struct Kinds {
  template <class T> struct A;
  template <class T> friend struct ALIGNED(64) A;
  template <class T> struct PACKED B;
  template <class T> friend struct ALIGNED(64) B;
  template <class T> struct ALIGNED(64) C;
  template <class T> friend struct PACKED C;
  template <class T> struct D;
  template <class T> friend struct PACKED D;
  template <class T> friend struct ALIGNED(64) D;
  template <class T> struct A { char c; T i; };
  template <class T> struct B { char c; T i; };
  template <class T> struct C { char c; T i; };
  template <class T> struct D { char c; T i; };
};
CHECK(Kinds::A<int>, 64, 64);
CHECK(Kinds::B<int>, 64, 64);
CHECK(Kinds::C<int>, 64, 64);
CHECK(Kinds::D<int>, 64, 64);
static_assert(__builtin_offsetof(Kinds::A<int>, i) == 4);
static_assert(__builtin_offsetof(Kinds::B<int>, i) == 1);
static_assert(__builtin_offsetof(Kinds::C<int>, i) == 1);
static_assert(__builtin_offsetof(Kinds::D<int>, i) == 1);

// `ms_struct`: the bit-fields of two types share no unit. clang and g++: 16,
// `z` at 8.
struct Ms {
  template <class T> struct ALIGNED(16) S;
  template <class T> friend struct __attribute__((ms_struct)) S;
  template <class T> struct S { char a : 4; T b : 4; char z; };
};
CHECK(Ms::S<int>, 16, 16);
static_assert(__builtin_offsetof(Ms::S<int>, z) == 8);

// A friend's `aligned` after one of an earlier declaration does not count.
// clang and g++: 64 for each of the two.
template <class T> struct ALIGNED(64) Stricter;
struct F1 { template <class T> friend struct ALIGNED(128) Stricter; };
template <class T> struct Stricter { char c; T i; };
CHECK(Stricter<int>, 64, 64);
template <class T> struct ALIGNED(64) Dependent;
struct F2 { template <class T> friend struct ALIGNED(sizeof(T)) Dependent; };
template <class T> struct Dependent { char c; T i; };
CHECK(Dependent<int>, 64, 64);
// clang and g++: 128.
template <class T> struct ALIGNED(128) Weaker;
struct F3 { template <class T> friend struct ALIGNED(64) Weaker; };
template <class T> struct Weaker { char c; T i; };
CHECK(Weaker<int>, 128, 128);
// A plain redeclaration in the friend's place. clang: 128 and 8, 4; g++: 64
// for each.
template <class T> struct ALIGNED(64) StricterPlain;
template <class T> struct ALIGNED(128) StricterPlain;
template <class T> struct StricterPlain { char c; T i; };
CHECK(StricterPlain<int>, 128, 128);
template <class T> struct ALIGNED(64) DependentPlain;
template <class T> struct ALIGNED(sizeof(T)) DependentPlain;
template <class T> struct DependentPlain { char c; T i; };
CHECK(DependentPlain<int>, 8, 4);
// An ordinary class. clang: 64; g++: 128.
struct ALIGNED(64) Ordinary;
struct F4 { friend struct ALIGNED(128) Ordinary; };
struct Ordinary { char c; int i; };
CHECK(Ordinary, 64, 64);
// The rule for templates is not applied to one: a friend's attributes are lost
// when an earlier declaration has some. clang: 5, 1, and 64 with `i` at 4;
// g++: 64, and `i` at 1.
struct PACKED OrdinaryPacked;
struct F6 { friend struct ALIGNED(64) OrdinaryPacked; };
struct OrdinaryPacked { char c; int i; };
CHECK(OrdinaryPacked, 5, 1);
struct ALIGNED(64) OrdinaryAligned;
struct F7 { friend struct PACKED OrdinaryAligned; };
struct OrdinaryAligned { char c; int i; };
CHECK(OrdinaryAligned, 64, 64);
static_assert(__builtin_offsetof(OrdinaryAligned, i) == 4);

// A template of an inline (or unnamed) namespace that an unqualified friend of
// the enclosing namespace reaches: the friend gives it nothing (clang; for g++
// it declares another template). clang and g++: 8, 4 for each.
namespace lib {
inline namespace v1 {
template <class T> struct InlinePacked;
template <class T> struct InlineAligned;
template <class T> struct InlineAfter { char c; T i; };
}
struct Friends {
  template <class T> friend struct PACKED InlinePacked;
  template <class T> friend struct ALIGNED(64) InlineAligned;
  template <class T> friend struct PACKED InlineAfter;
};
inline namespace v1 {
template <class T> struct InlinePacked { char c; T i; };
template <class T> struct InlineAligned { char c; T i; };
}
}
CHECK(lib::InlinePacked<int>, 8, 4);
CHECK(lib::InlineAligned<int>, 8, 4);
CHECK(lib::InlineAfter<int>, 8, 4);

// A dependent `aligned` on an earlier declaration, which kiln and clang do not
// inherit: a friend's layout attributes count for a definition in the same
// class or block only. clang: the numbers here; g++, which inherits it, 32, 32
// (`T` 4 bytes) but for DependentSame: 8, 4.
template <class T> struct ALIGNED(sizeof(T) * 8) DependentPacked;
template <class T> struct ALIGNED(sizeof(T)) DependentSame;
template <class T> struct ALIGNED(sizeof(T) * 8) DependentAligned;
struct DependentFriends {
  template <class T> friend struct PACKED DependentPacked;
  template <class T> friend struct PACKED DependentSame;
  template <class T> friend struct ALIGNED(128) DependentAligned;
};
template <class T> struct DependentPacked { char c; T i; };
template <class T> struct DependentSame { char c; T i; };
template <class T> struct DependentAligned { char c; T i; };
CHECK(DependentPacked<int>, 8, 4);
CHECK(DependentSame<int>, 8, 4);
static_assert(__builtin_offsetof(DependentSame<int>, i) == 4);
CHECK(DependentAligned<int>, 8, 4);
struct DependentIn {
  template <class T> struct ALIGNED(sizeof(T) * 8) A;
  template <class T> friend struct ALIGNED(128) A;
  template <class T> struct A { char c; T i; };
  template <class T> struct ALIGNED(sizeof(T) * 8) P;
  template <class T> friend struct PACKED P;
  template <class T> struct P { char c; T i; };
  template <class T> struct ALIGNED(sizeof(T) * 8) Both;
  template <class T> friend struct ALIGNED(128) Both;
  template <class T> struct ALIGNED(32) Both { char c; T i; };
  template <class T> struct ALIGNED(sizeof(T) * 8) Out;
  template <class T> friend struct ALIGNED(128) Out;
};
template <class T> struct DependentIn::Out { char c; T i; };
CHECK(DependentIn::A<int>, 128, 128);
CHECK(DependentIn::P<int>, 5, 1);
CHECK(DependentIn::Both<int>, 128, 128);
CHECK(DependentIn::Out<int>, 8, 4);
template <class U> struct DependentMember {
  struct ALIGNED(sizeof(U) * 8) S;
  friend struct ALIGNED(128) S;
  struct S { char c; U i; };
};
CHECK(DependentMember<int>::S, 128, 128);

// The same on a class of a function template's block. clang: 5, 1; g++: 32, 32.
template <class T> void localDependent() {
  struct ALIGNED(sizeof(T) * 8) S;
  struct F { friend struct PACKED S; };
  struct S { char c; T i; };
  CHECK(S, 5, 1);
}
template void localDependent<int>();
// And on a friend after the definition, which is dropped with a warning. clang:
// 8, 4; g++: 32, 32.
template <class T> struct ALIGNED(sizeof(T) * 8) DependentAfter;
template <class T> struct DependentAfter { char c; T i; };
struct DependentAfterFriend {
  template <class T> friend struct PACKED ::DependentAfter;
};
CHECK(DependentAfter<int>, 8, 4);

// A friend declaration after the definition of a class in a function template's
// block gives nothing; kiln and clang warn. clang: 8, 4; g++: 5, 1.
template <class T> void localAfter() {
  struct S { char c; T i; };
  struct F { friend struct PACKED S; };
  CHECK(S, 8, 4);
}
template void localAfter<int>();

// A template that an unqualified friend reaches through a using-declaration
// gets nothing. clang: 8, 4 for each; g++: 5, 1 and 64, 64.
namespace used {
template <class T> struct UsedPacked;
template <class T> struct UsedAligned;
}
using used::UsedPacked;
using used::UsedAligned;
struct UsingFriends {
  template <class T> friend struct PACKED UsedPacked;
  template <class T> friend struct ALIGNED(64) UsedAligned;
};
namespace used {
template <class T> struct UsedPacked { char c; T i; };
template <class T> struct UsedAligned { char c; T i; };
}
CHECK(used::UsedPacked<int>, 8, 4);
CHECK(used::UsedAligned<int>, 8, 4);

// A friend template declared in a templated class gives nothing. clang and
// g++: 8, 4 for each.
template <class T> struct InTemplate {
  template <class U> struct S;
  template <class U> friend struct PACKED S;
  template <class U> struct S { char c; U i; };
  template <class U> struct A;
  template <class U> friend struct ALIGNED(64) A;
  template <class U> struct A { char c; U i; };
  template <class U> struct Out;
  template <class U> friend struct PACKED Out;
  template <class V> struct Deep {
    template <class U> struct S;
    template <class U> friend struct PACKED S;
    template <class U> struct S { char c; U i; };
  };
  // A member class that is no template follows the rule: 5, 1.
  struct M;
  friend struct PACKED M;
  struct M { char c; T i; };
};
template <class T> template <class U> struct InTemplate<T>::Out { char c; U i; };
CHECK(InTemplate<int>::S<int>, 8, 4);
CHECK(InTemplate<int>::A<int>, 8, 4);
CHECK(InTemplate<int>::Out<int>, 8, 4);
CHECK(InTemplate<int>::Deep<int>::S<int>, 8, 4);
CHECK(InTemplate<int>::M, 5, 1);
template <class T> struct InTemplate<T *> {
  template <class U> struct S;
  template <class U> friend struct PACKED S;
  template <class U> struct S { char c; U i; };
};
CHECK(InTemplate<int *>::S<int>, 8, 4);
// Also one that names a template at namespace scope. clang and g++: 8, 4.
template <class T> struct Befriended;
template <class U> struct Befriends {
  template <class T> friend struct PACKED Befriended;
};
Befriends<int> befriends;
template <class T> struct Befriended { char c; T i; };
CHECK(Befriended<int>, 8, 4);
// By a qualified name, before and after the definition. clang: 8, 4; g++ counts
// it, also with the befriending class not instantiated: 5, 1.
template <class T> struct BefriendedQualified;
template <class T> struct BefriendedAfter { char c; T i; };
template <class U> struct BefriendsQualified {
  template <class T> friend struct PACKED ::BefriendedQualified;
  template <class T> friend struct PACKED ::BefriendedAfter;
};
BefriendsQualified<int> befriendsQualified;
template <class T> struct BefriendedQualified { char c; T i; };
CHECK(BefriendedQualified<int>, 8, 4);
CHECK(BefriendedAfter<int>, 8, 4);
// An explicit specialization is no templated class. clang and g++: 5, 1.
template <> struct InTemplate<char> {
  template <class U> struct S;
  template <class U> friend struct PACKED S;
  template <class U> struct S { char c; U i; };
};
CHECK(InTemplate<char>::S<int>, 5, 1);
