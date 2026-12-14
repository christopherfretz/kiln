//@ std: c++20

// The written-reference keys sweep enables the base-read audit for this unit.
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool, class A, class B> struct Pick { using type = A; };
template <class A, class B> struct Pick<false, A, B> { using type = B; };

struct A {};
struct alignas(32) B {};
template <class T> struct Embedded : Pick<noexcept(W<T>()), A, B>::type {};
struct Nested { Embedded<long> member; };

struct Base { virtual ~Base(); };
// Selecting each deleting destructor reads the layout of Nested and its
// member's base choice, including when the second query reuses that layout.
struct Holder : Base { Nested object; };
struct CachedHolder : Base { Nested object; };
