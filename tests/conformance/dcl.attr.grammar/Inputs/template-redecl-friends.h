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

// A friend declaration after the definition, which has an attribute or stands
// at namespace scope, changes nothing. clang: 16 with `i` at 4, and 8, 4;
// g++ packs both.
struct After {
  template <class T> struct ALIGNED(16) S { char c; T i; };
  template <class T> friend struct PACKED S;
};
CHECK(After::S<int>, 16, 16);
static_assert(__builtin_offsetof(After::S<int>, i) == 4);
template <class T> struct AfterNs { char c; T i; };
struct F5 { template <class T> friend struct PACKED AfterNs; };
CHECK(AfterNs<int>, 8, 4);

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
// An explicit specialization is no templated class. clang and g++: 5, 1.
template <> struct InTemplate<char> {
  template <class U> struct S;
  template <class U> friend struct PACKED S;
  template <class U> struct S { char c; U i; };
};
CHECK(InTemplate<char>::S<int>, 5, 1);
