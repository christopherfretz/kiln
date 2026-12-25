// Class templates and member classes whose layout attributes are on an
// earlier declaration than the definition. Shared by the text, PCH and
// module tests template-redecl-class-*.cpp (WP-5800).
#ifndef TEMPLATE_REDECL_CLASSES_H
#define TEMPLATE_REDECL_CLASSES_H
#define PACKED __attribute__((packed))
#define ALIGNED(n) __attribute__((aligned(n)))
#define BODY { char c; T i; }

// One attribute, on each place of the chain.
template <class T> struct PACKED First;
template <class T> struct First BODY;
template <class T> struct Middle;
template <class T> struct [[gnu::packed]] Middle;
template <class T> struct Middle;
template <class T> struct Middle BODY;
template <class T> struct PACKED Def BODY;
template <class T> struct ALIGNED(64) AlignFirst;
template <class T> struct AlignFirst BODY;
template <class T> union ALIGNED(64) UnionFirst;
template <class T> union UnionFirst BODY;
template <class T> class PACKED ClassFirst;
template <class T> class ClassFirst { public: char c; T i; };

// Attributes of several declarations.
template <class T> struct PACKED Both;
template <class T> struct ALIGNED(2) Both BODY;
template <class T> struct ALIGNED(64) StrictFirst;
template <class T> struct ALIGNED(16) StrictFirst BODY;
template <class T> struct ALIGNED(16) StrictLast;
template <class T> struct ALIGNED(64) StrictLast BODY;
template <class T> struct ALIGNED(32) Steps;
template <class T> struct PACKED Steps;
template <class T> struct Steps BODY;
template <class T> struct alignas(32) Keyword;
template <class T> struct alignas(32) Keyword BODY;
template <class T> struct ALIGNED(64) GnuThenKeyword;
template <class T> struct alignas(32) GnuThenKeyword BODY;

// A dependent alignment on either side stops the inheritance of alignments
// at that step, not that of `packed`.
template <class T> struct ALIGNED(sizeof(T) * 8) DepFirst;
template <class T> struct DepFirst BODY;
template <class T> struct ALIGNED(sizeof(T) * 8) DepDef BODY;
template <class T> struct ALIGNED(64) DepLast;
template <class T> struct ALIGNED(sizeof(T) * 2) DepLast BODY;
template <class T> struct PACKED ALIGNED(sizeof(T) * 8) DepPacked;
template <class T> struct DepPacked BODY;

// An attribute after the definition does not count (it warns).
template <class T> struct After BODY;
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wignored-attributes"
template <class T> struct PACKED After;
#pragma clang diagnostic pop

// First declared by a friend declaration.
struct Befriends { template <class T> friend struct PACKED Friend; };
template <class T> struct Friend BODY;

// Members of a class template.
template <class U> struct Outer {
  struct PACKED M;
  struct ALIGNED(64) A;
  template <class T> struct PACKED MT;
  template <class T> struct PACKED In;
  template <class T> struct In BODY;
  template <class T> struct P;
  template <class T> struct PACKED P<T *>;
  template <class T> struct P<T *> { char c; int i; };
};
template <class U> struct Outer<U>::M { char c; U i; };
template <class U> struct Outer<U>::A { char c; U i; };
template <class U> template <class T> struct Outer<U>::MT { char c; U i; T t; };

// An explicit specialization of a member merges its own declarations and
// takes nothing from the member of the template.
template <> struct Outer<short>::M { char c; int i; };
template <> struct Outer<long>::A;
template <> struct PACKED Outer<long>::A;
template <> struct Outer<long>::A { char c; int i; };
template <> template <class T> struct ALIGNED(32) Outer<short>::MT;
template <> template <class T> struct Outer<short>::MT { char c; int i; };

// Partial and explicit specializations keep their definition's own.
template <class T> struct PACKED Spec;
template <class T> struct Spec BODY;
template <class T> struct PACKED Spec<T *>;
template <class T> struct Spec<T *> { char c; int i; };
template <class T> struct Spec<T &>;
template <class T> struct PACKED Spec<T &> { char c; int i; };
template <> struct Spec<char>;
template <> struct Spec<char> { char c; int i; };
template <> struct PACKED Spec<long>;
template <> struct Spec<long> { char c; int i; };
template <> struct Spec<short>;
template <> struct PACKED Spec<short> { char c; int i; };

template <class T> int local_class() {
  struct PACKED L;
  struct L BODY;
  return sizeof(L);
}
template <class T> constexpr int local_size = sizeof(First<T>);
#undef BODY
#undef PACKED
#undef ALIGNED
#endif
