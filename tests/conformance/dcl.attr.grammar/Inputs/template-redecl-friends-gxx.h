#define PACKED __attribute__((packed))
#define ALIGNED(n) __attribute__((aligned(n)))
#define CHECK(type, size, align) \
  static_assert(sizeof(type) == size && alignof(type) == align)

// `packed` on a friend declaration after a plain one, the definition at
// namespace scope. clang 22 / 19: 8, 4; g++ 13 / 14 / 16.1: 5, 1.
struct Class;
struct F1 { friend struct PACKED Class; };
struct Class { char c; int i; };
CHECK(Class, 5, 1);
template <class T> struct Template;
struct F2 { template <class T> friend struct PACKED Template; };
template <class T> struct Template { char c; T i; };
CHECK(Template<int>, 5, 1);
struct Outer {
  struct M;
  friend struct PACKED M;
  template <class T> struct MT;
  template <class T> friend struct PACKED MT;
};
struct Outer::M { char c; int i; };
template <class T> struct Outer::MT { char c; T i; };
CHECK(Outer::M, 5, 1);
CHECK(Outer::MT<int>, 5, 1);
// A linkage specification around the first declaration is no namespace.
extern "C++" { template <class T> struct Linkage; }
struct FL { template <class T> friend struct PACKED Linkage; };
template <class T> struct Linkage { char c; T i; };
CHECK(Linkage<int>, 5, 1);
// Nor is a namespace another one where it is reopened.
namespace reopened { template <class T> struct S; }
namespace reopened {
struct F { template <class T> friend struct PACKED S; };
}
namespace reopened { template <class T> struct S { char c; T i; }; }
CHECK(reopened::S<int>, 5, 1);
// The name is qualified, and the declaration before is another class's friend.
namespace befriended {
template <class T> struct S;
struct F { template <class T> friend struct S; };
}
struct FQ { template <class T> friend struct PACKED befriended::S; };
namespace befriended { template <class T> struct S { char c; T i; }; }
CHECK(befriended::S<int>, 5, 1);
template <class T> struct OuterTemplate {
  struct M;
  friend struct PACKED M;
};
template <class T> struct OuterTemplate<T>::M { char c; T i; };
CHECK(OuterTemplate<int>::M, 5, 1);
template <> struct OuterTemplate<char> {
  template <class U> struct MT;
  template <class U> friend struct PACKED MT;
};
template <class U> struct OuterTemplate<char>::MT { char c; U i; };
CHECK(OuterTemplate<char>::MT<int>, 5, 1);

// `ms_struct` on the friend. clang: 4, 4; g++: 8, 4.
template <class T> struct Ms;
struct F6 { template <class T> friend struct __attribute__((ms_struct)) Ms; };
template <class T> struct Ms { char a : 4; T b : 4; };
CHECK(Ms<int>, 8, 4);

// `aligned(64)` on the friend alone. clang: 8, 4; g++: 64, 64.
template <class T> struct Aligned;
struct F3 { template <class T> friend struct ALIGNED(64) Aligned; };
template <class T> struct Aligned { char c; T i; };
CHECK(Aligned<int>, 64, 64);
// `packed` first, `aligned(64)` on the friend. clang: 5, 1; g++: 64, 64.
template <class T> struct PACKED PackedFirst;
struct F4 { template <class T> friend struct ALIGNED(64) PackedFirst; };
template <class T> struct PackedFirst { char c; T i; };
CHECK(PackedFirst<int>, 64, 64);
static_assert(__builtin_offsetof(PackedFirst<int>, i) == 1);
// `aligned(128)` on the friend alone. clang: 8, 4; g++: 128, 128.
template <class T> struct Only;
struct F5 { template <class T> friend struct ALIGNED(128) Only; };
template <class T> struct Only { char c; T i; };
CHECK(Only<int>, 128, 128);
// `aligned(64)` first, `aligned(128)` on the friend, the definition in the
// same class. clang: 128, 128; g++: 64, 64.
struct StricterIn {
  template <class T> struct ALIGNED(64) S;
  template <class T> friend struct ALIGNED(128) S;
  template <class T> struct S { char c; T i; };
};
CHECK(StricterIn::S<int>, 64, 64);

// A friend declaration after the definition and before the first
// instantiation, its name qualified or not. clang drops the attribute with a
// warning (8, 4; 16 with `i` at 4; 32 with `i` at 4); g++: the numbers here.
template <class T> struct AfterPacked { char c; T i; };
template <class T> struct AfterPackedQualified { char c; T i; };
template <class T> struct AfterAligned { char c; T i; };
template <class T> struct AfterAlignedQualified { char c; T i; };
template <class T> struct ALIGNED(16) AfterBoth { char c; T i; };
template <class T> struct ALIGNED(16) AfterBothQualified { char c; T i; };
// The class's `aligned` on an earlier declaration alone. clang: 32, 32, `i` at 4.
template <class T> struct ALIGNED(32) AfterInherited;
template <class T> struct AfterInherited { char c; T i; };
struct F7 {
  template <class T> friend struct PACKED AfterInherited;
  template <class T> friend struct PACKED AfterPacked;
  template <class T> friend struct PACKED ::AfterPackedQualified;
  template <class T> friend struct ALIGNED(64) AfterAligned;
  template <class T> friend struct ALIGNED(64) ::AfterAlignedQualified;
  template <class T> friend struct PACKED AfterBoth;
  template <class T> friend struct PACKED ::AfterBothQualified;
};
CHECK(AfterPacked<int>, 5, 1);
CHECK(AfterPackedQualified<int>, 5, 1);
CHECK(AfterAligned<int>, 64, 64);
CHECK(AfterAlignedQualified<int>, 64, 64);
CHECK(AfterBoth<int>, 16, 16);
CHECK(AfterBothQualified<int>, 16, 16);
static_assert(__builtin_offsetof(AfterBoth<int>, i) == 1);
CHECK(AfterInherited<int>, 32, 32);
static_assert(__builtin_offsetof(AfterInherited<int>, i) == 1);
static_assert(__builtin_offsetof(AfterBothQualified<int>, i) == 1);
struct AfterMember {
  template <class T> struct S { char c; T i; };
  template <class T> friend struct PACKED S;
  template <class T> struct ALIGNED(32) A { char c; T i; };
  template <class T> friend struct PACKED A;
};
CHECK(AfterMember::S<int>, 5, 1);
CHECK(AfterMember::A<int>, 32, 32);
static_assert(__builtin_offsetof(AfterMember::A<int>, i) == 1);
template <class U> struct AfterInTemplate {
  struct M { char c; U i; };
  friend struct PACKED M;
};
CHECK(AfterInTemplate<int>::M, 5, 1);
// A specialization that exists but is not instantiated yet, and an explicit and
// a partial one, are no instantiation of the template.
template <class T> struct Named { char c; T i; };
extern Named<int> *named;
template <> struct Named<char> { char c; int i; };
template <class T> struct Named<T *> { char c; int i; };
CHECK(Named<char>, 8, 4);
CHECK(Named<char *>, 8, 4);
struct F8 { template <class T> friend struct PACKED Named; };
CHECK(Named<int>, 5, 1);

// After an instantiation: the specializations instantiated before stay as they
// are, those instantiated later have the attribute. clang drops it for all of
// them (the number of the plain struct); g++: the numbers here.
template <class T> struct Split { char c; T i; };
template <class T> struct SplitQualified { char c; T i; };
template <class T> struct SplitAligned { char c; T i; };
template <class T> struct SplitAlignedQualified { char c; T i; };
struct Holds : Split<int> { SplitQualified<int> m; };
void takes(int = sizeof(SplitAligned<int>));
extern template struct SplitAlignedQualified<int>;
extern Split<long long> *notYet;
// Complete, and nothing has asked for the layout.
inline char reads(Split<char16_t> *p) { return p->c; }
struct F12 {
  template <class T> friend struct PACKED Split;
  template <class T> friend struct PACKED ::SplitQualified;
  template <class T> friend struct ALIGNED(64) SplitAligned;
  template <class T> friend struct ALIGNED(64) ::SplitAlignedQualified;
};
CHECK(Holds, 16, 4);
CHECK(Split<int>, 8, 4);
CHECK(Split<char16_t>, 4, 2);
CHECK(Split<long long>, 9, 1);
CHECK(Split<short>, 3, 1);
CHECK(SplitQualified<int>, 8, 4);
CHECK(SplitQualified<short>, 3, 1);
CHECK(SplitAligned<int>, 8, 4);
CHECK(SplitAligned<short>, 64, 64);
CHECK(SplitAlignedQualified<int>, 8, 4);
CHECK(SplitAlignedQualified<short>, 64, 64);
// A second friend between two instantiations.
struct F13 { template <class T> friend struct ALIGNED(32) Split; };
CHECK(Split<int>, 8, 4);
CHECK(Split<short>, 3, 1);
CHECK(Split<long>, 32, 32);
static_assert(__builtin_offsetof(Split<long>, i) == 1);
// A member class template.
struct SplitOuter {
  template <class T> struct S { char c; T i; };
  struct G;
};
CHECK(SplitOuter::S<int>, 8, 4);
struct SplitOuter::G { template <class T> friend struct PACKED S; };
CHECK(SplitOuter::S<int>, 8, 4);
CHECK(SplitOuter::S<short>, 3, 1);

// The friend of a member class is in a class defined out of the template. The
// member class of a specialization is instantiated by its own use, not with the
// enclosing class. clang: 8, 4 and 4, 2.
template <class U> struct Member { struct M { char c; U i; }; struct G; };
template <class U> struct Member<U>::G { friend struct PACKED M; };
CHECK(Member<int>::M, 5, 1);
CHECK(Member<short>::M, 3, 1);
template <class U> struct MemberSplit {
  struct M { char c; U i; };
  struct A { char c; U i; };
  struct G;
};
CHECK(MemberSplit<int>::M, 8, 4);
CHECK(MemberSplit<int>::A, 8, 4);
MemberSplit<long long> enclosing;
template <class U> struct MemberSplit<U>::G {
  friend struct PACKED M;
  friend struct ALIGNED(64) A;
};
MemberSplit<short>::G instantiatedFriend;
CHECK(MemberSplit<int>::M, 8, 4);
CHECK(MemberSplit<int>::A, 8, 4);
CHECK(MemberSplit<long long>::M, 9, 1);
CHECK(MemberSplit<short>::M, 3, 1);
CHECK(MemberSplit<short>::A, 64, 64);
// A member class of a member class, and of a member class template.
template <class U> struct Nested {
  struct N { struct M { char c; U i; }; struct G; };
  template <class V> struct T { struct M { char c; V i; }; struct G; };
};
CHECK(Nested<int>::N::M, 8, 4);
CHECK(Nested<int>::T<int>::M, 8, 4);
template <class U> struct Nested<U>::N::G { friend struct PACKED M; };
template <class U> template <class V> struct Nested<U>::T<V>::G {
  friend struct PACKED M;
};
CHECK(Nested<int>::N::M, 8, 4);
CHECK(Nested<short>::N::M, 3, 1);
CHECK(Nested<int>::T<int>::M, 8, 4);
CHECK(Nested<int>::T<short>::M, 3, 1);
CHECK(Nested<short>::T<int>::M, 5, 1);

// A class in a function template's block, with `aligned(16)` on the definition
// too. clang: 8, 4 and 16, 16 with `i` at 4, with a warning.
template <class T> void localAfter() {
  struct S { char c; T i; };
  struct ALIGNED(16) A { char c; T i; };
  struct F { friend struct PACKED S; friend struct PACKED A; };
  CHECK(S, 5, 1);
  CHECK(A, 16, 16);
  static_assert(__builtin_offsetof(A, i) == 1);
}
template void localAfter<int>();

// Neither compiler's answer (docs/status/deviations.md): the friend's
// attribute as in g++, the others merged as in clang.
// `ms_struct` on the friend, `packed` on the definition. clang: 2, 1; g++: 6, 1.
template <class T> struct MsPacked;
struct F9 { template <class T> friend struct __attribute__((ms_struct)) MsPacked; };
template <class T> struct PACKED MsPacked { char a : 4; T b : 4; char z; };
CHECK(MsPacked<int>, 12, 4);
// A dependent `aligned` on a declaration after the friend. clang: 8, 4;
// g++: 32, 32 with `i` at 1.
template <class T> struct LateDependent;
struct F10 { template <class T> friend struct PACKED LateDependent; };
template <class T> struct ALIGNED(sizeof(T) * 8) LateDependent;
template <class T> struct LateDependent { char c; T i; };
CHECK(LateDependent<int>, 5, 1);
// Two different `aligned`. clang: 64, 32 (not packed); g++: 32, 16.
template <class T> struct ALIGNED(16) TwoAligned;
struct F11 { template <class T> friend struct PACKED TwoAligned; };
template <class T> struct ALIGNED(32) TwoAligned { char c; T i; char d[27]; };
CHECK(TwoAligned<int>, 32, 32);
// The same around an `aligned` friend. clang: 64, 64; g++: 16, 16.
struct ThreeAligned {
  template <class T> struct ALIGNED(16) S;
  template <class T> friend struct ALIGNED(64) S;
  template <class T> struct ALIGNED(32) S { char c; T i; };
};
CHECK(ThreeAligned::S<int>, 32, 32);
// A dependent one first, on a class of a function template's block. clang: 64,
// 64; g++: 32, 32.
template <class T> void localClass() {
  struct ALIGNED(sizeof(T) * 8) S;
  struct F { friend struct ALIGNED(64) S; };
  struct S { char c; T i; };
  CHECK(S, 8, 4);
}
template void localClass<int>();
