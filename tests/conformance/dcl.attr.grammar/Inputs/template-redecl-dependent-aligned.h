// The declarations of template-redecl-dependent-aligned-*.cpp. In each CHECK
// the size and alignment are kiln's and clang's, "g++" is the answer of g++
// 13, 14 and 16.1, which inherits a dependent `aligned`.
#define PACKED __attribute__((packed))
#define ALIGNED(n) __attribute__((aligned(n)))
#define CHECK(type, size, align)                                               \
  static_assert(sizeof(type) == size && alignof(type) == align)

// On the first declaration alone. g++: 32, 32.
template <class T> struct ALIGNED(sizeof(T) * 8) First;
template <class T> struct First { char c; T i; };
CHECK(First<int>, 8, 4);

// The operand names a constant template parameter. g++: 32, 32.
template <int N> struct ALIGNED(N) Value;
template <int N> struct Value { char c; int i; };
CHECK(Value<32>, 8, 4);

// Of two earlier declarations, on either one. g++: 32, 32.
template <class T> struct ALIGNED(sizeof(T) * 8) OneOfTwo;
template <class T> struct OneOfTwo;
template <class T> struct OneOfTwo { char c; T i; };
CHECK(OneOfTwo<int>, 8, 4);
template <class T> struct TwoOfTwo;
template <class T> struct ALIGNED(sizeof(T) * 8) TwoOfTwo;
template <class T> struct TwoOfTwo { char c; T i; };
CHECK(TwoOfTwo<int>, 8, 4);

// A union, a member class template and a member class of a class template,
// defined out of the class. g++: 32, 32.
template <class T> union ALIGNED(sizeof(T) * 8) Union;
template <class T> union Union { char c; T i; };
CHECK(Union<int>, 4, 4);
struct Members { template <class T> struct ALIGNED(sizeof(T) * 8) M; };
template <class T> struct Members::M { char c; T i; };
CHECK(Members::M<int>, 8, 4);
template <class T> struct Around { struct ALIGNED(sizeof(T) * 8) M; };
template <class T> struct Around<T>::M { char c; T i; };
CHECK(Around<int>::M, 8, 4);

// The definition's own `aligned` counts, not the stricter earlier one.
// g++: 32, 32.
template <class T> struct ALIGNED(sizeof(T) * 8) Weaker;
template <class T> struct ALIGNED(16) Weaker { char c; T i; };
CHECK(Weaker<int>, 16, 16);
template <class T> struct ALIGNED(sizeof(T) * 8) WeakerDependent;
template <class T> struct ALIGNED(sizeof(T) * 4) WeakerDependent { char c; T i; };
CHECK(WeakerDependent<int>, 16, 16);

// The same operand on the definition too, and a dependent `aligned` on the
// definition alone: every compiler has these.
template <class T> struct ALIGNED(sizeof(T) * 8) Both;
template <class T> struct ALIGNED(sizeof(T) * 8) Both { char c; T i; };
CHECK(Both<int>, 32, 32);
template <class T> struct Definition;
template <class T> struct ALIGNED(sizeof(T) * 8) Definition { char c; T i; };
CHECK(Definition<int>, 32, 32);

// No operand that depends on a parameter: every compiler inherits it.
template <class T> struct ALIGNED(32) Plain;
template <class T> struct Plain { char c; T i; };
CHECK(Plain<int>, 32, 32);

// A partial specialization: no compiler gives it an earlier declaration's.
template <class T> struct Partial;
template <class T> struct ALIGNED(sizeof(T) * 8) Partial<T *>;
template <class T> struct Partial<T *> { char c; T i; };
CHECK(Partial<int *>, 8, 4);
