// `__has_trivial_*` and `__has_nothrow_*` of a class whose only declared copy
// or move member of a kind is ruled out by its constraints. The class is
// trivially copyable by the wording ([special]/6: the member is not eligible),
// clang says no, and these builtins follow clang, also through their "is a POD"
// shortcut (WP-6272, docs/status/deviations.md).
//@ std: c++20
//@ args: -Wno-deprecated-builtins
//@ skip(gcc): g++ says 1111 in every line
//@ strict-diags
template <class T> constexpr int answers =
    __has_trivial_assign(T) * 1000 + __has_trivial_copy(T) * 100 + __has_nothrow_assign(T) * 10 + __has_nothrow_copy(T);
template <class Z> struct AssignDeleted { int i; AssignDeleted &operator=(const AssignDeleted &) requires false = delete; };
template <class Z> struct AssignDefaulted { int i; AssignDefaulted &operator=(const AssignDefaulted &) requires false = default; };
template <class Z> struct AssignProvided { int i; AssignProvided &operator=(const AssignProvided &) requires false; };
template <class Z> union UnionAssign { int i; UnionAssign &operator=(const UnionAssign &) requires false = delete; };
template <class Z> struct CopyDeleted { int i; CopyDeleted() = default; CopyDeleted(const CopyDeleted &) requires false = delete; };
template <class Z> struct CopyDefaulted { int i; CopyDefaulted() = default; CopyDefaulted(const CopyDefaulted &) requires false = default; };
template <class Z> struct CopyProvided { int i; CopyProvided() = default; CopyProvided(const CopyProvided &) requires false; };
template <class Z> struct MoveAssign { int i; MoveAssign &operator=(MoveAssign &&) requires false = delete; };
template <class Z> struct MoveCtor { int i; MoveCtor() = default; MoveCtor(MoveCtor &&) requires false = delete; };
template <class Z> struct Both { int i; Both &operator=(const Both &) requires false; Both &operator=(const Both &) = default; };
struct Plain { int i; };
struct ConstMember { const Plain p; int i; };
static_assert(answers<AssignDeleted<int>> == 101 && answers<AssignDefaulted<int>> == 111 && answers<AssignProvided<int>> == 101);
static_assert(answers<UnionAssign<int>> == 101);
static_assert(answers<CopyDeleted<int>> == 1010 && answers<CopyDefaulted<int>> == 1011 && answers<CopyProvided<int>> == 1010);
// The implicit member that remains, or the other member of the kind, decides.
static_assert(answers<MoveAssign<int>> == 1111 && answers<MoveCtor<int>> == 1111 && answers<Both<int>> == 1111);
static_assert(answers<Plain> == 1111 && answers<ConstMember> == 1111);
#ifdef __KILN__
static_assert(__is_trivially_copyable(AssignDeleted<int>) && __is_trivially_copyable(CopyDeleted<int>));
#endif
