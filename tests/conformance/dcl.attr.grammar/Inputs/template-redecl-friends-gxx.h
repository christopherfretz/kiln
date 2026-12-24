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
