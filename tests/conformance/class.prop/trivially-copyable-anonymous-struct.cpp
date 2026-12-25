// A class with an anonymous struct whose member leaves it little to be copied
// with answers as clang, not as the same class with a named struct
// (docs/status/deviations.md; WP-6566 decides these).
//@ std: c++17
//@ skip(gcc): g++ allows no member with a constructor in an anonymous struct
struct Moved { int i; Moved &operator=(Moved &&); };
struct Anonymous { struct { Moved m; }; Anonymous(const Anonymous &) = default; };
static_assert(__is_trivially_copyable(Anonymous));

struct Variadic { int i; Variadic(const Variadic &, ...) = delete; Variadic(Variadic &&) = default; };
struct AnonymousV { struct { Variadic m; }; };
static_assert(!__is_trivially_copyable(AnonymousV));

// A `const` member leaves the anonymous struct's move assignment nothing to
// call, which clang counts against it. A class around it calls the copy
// assignment, which a `volatile` member rules out too.
struct NoDtor { int i; ~NoDtor() = delete; };
struct AnonymousD { struct { NoDtor m; }; };
struct AnonymousC { struct { const NoDtor m; }; };
struct AnonymousU { struct { union { const NoDtor m; int j; }; int k; }; };
struct Around { AnonymousC m; };
struct AnonymousQ { struct { volatile NoDtor m; }; };
struct AroundQ { AnonymousQ m; };
struct BaseQ : AnonymousQ {};
static_assert(__is_trivially_copyable(NoDtor) && __is_trivially_copyable(AnonymousD));
static_assert(!__is_trivially_copyable(AnonymousC) && !__is_trivially_copyable(AnonymousU) && __is_trivially_copyable(Around));
static_assert(!__is_trivially_copyable(AnonymousQ) && !__is_trivially_copyable(AroundQ) && !__is_trivially_copyable(BaseQ));

// The anonymous union's own type is not trivially copyable.
struct UnionV { union { Variadic m; int j; }; };
static_assert(!__has_unique_object_representations(UnionV));
