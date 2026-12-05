// WP-4579, [dcl.constexpr]/1 and [dcl.inline]/6.
//@ expect: compile-ok
//@ std: c++17
//@ strict-diags
//@ args: -Wdeprecated
//@ diag: 17:34 warning "out-of-line definition of constexpr static data member is redundant in C++17 and is deprecated"

struct OwnInitializer { static const int x = 1; };
constexpr int OwnInitializer::x;
static_assert(OwnInitializer::x == 1, "value");

struct NewDefinition { static const int x; };
constexpr int NewDefinition::x = 2;
static_assert(NewDefinition::x == 2, "value");

struct ExistingConstexpr { static constexpr int x = 3; };
constexpr int ExistingConstexpr::x;
static_assert(ExistingConstexpr::x == 3, "value");
