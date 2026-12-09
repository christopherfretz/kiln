// [basic.link]/15.1.2: an in-class initializer of a static data member or
// member variable template is ignored for TU-local entity exposure (neither an
// error nor a -WTU-local-entity-exposure warning), while deprecation
// suppression for a deprecated static member's in-class initializer still
// applies without making the member an exposure owner.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
export module M;
static int helper() { return 1; }
struct [[deprecated]] Old {};
export struct S1 { static inline int v = helper(); };
export template<class T> struct S3 { static inline int v = helper(); };
export struct S5 { template<class U> static inline int v = helper(); };
export struct S6 { [[deprecated]] static inline int mv = sizeof(Old); };
export struct S7 { template<class U> [[deprecated]] static constexpr int mv = sizeof(Old); };
