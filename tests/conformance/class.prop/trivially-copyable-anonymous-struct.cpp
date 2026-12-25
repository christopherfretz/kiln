// [class.prop]/1, [special]/6: a class with an anonymous struct is trivially
// copyable where the same class with a named struct is. In both forms clang
// and g++ differ and kiln follows the wording (WP-6272).
//@ std: c++17
//@ skip(clang): clang answers the opposite for all of them (docs/status/deviations.md)
struct Moved { int i; Moved &operator=(Moved &&); };
struct Anonymous { struct { Moved m; }; Anonymous(const Anonymous &) = default; };
struct Named { struct { Moved m; } n; Named(const Named &) = default; };
// No copy or move member is left that is not deleted.
static_assert(!__is_constructible(Anonymous, const Anonymous &) && !__is_constructible(Anonymous, Anonymous));
static_assert(!__is_assignable(Anonymous &, const Anonymous &) && !__is_assignable(Anonymous &, Anonymous));
static_assert(!__is_trivially_copyable(Anonymous) && !__is_trivially_copyable(Named));
static_assert(!__has_unique_object_representations(Anonymous) && !__has_unique_object_representations(Named));

struct Variadic { int i; Variadic(const Variadic &, ...) = delete; Variadic(Variadic &&) = default; };
struct AnonymousV { struct { Variadic m; }; };
struct NamedV { struct { Variadic m; } n; };
// The move constructor is left, and it is trivial.
static_assert(!__is_constructible(AnonymousV, const AnonymousV &) && __is_trivially_constructible(AnonymousV, AnonymousV));
static_assert(__is_trivially_copyable(AnonymousV) && __is_trivially_copyable(NamedV));
static_assert(__has_unique_object_representations(AnonymousV) && __has_unique_object_representations(NamedV));
