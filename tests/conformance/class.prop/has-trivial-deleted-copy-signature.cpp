// [class.copy.ctor]/11, [class.copy.assign]/9: a deleted copy or move member
// whose signature is not the implicit one's is not trivial. It is not
// eligible either ([special]/6), so `__is_trivially_copyable` says yes where
// the rest of the class allows it, as g++ (trivially-copyable-matrix-gcc.cpp).
// `__has_trivial_*`, `__has_nothrow_*` and the `va_arg` warning are clang
// extensions and count the member as clang does (WP-6272).
//@ std: c++20
//@ args: -Wno-deprecated-builtins -Wno-error=non-pod-varargs
//@ diag: 43:29 warning "second argument to 'va_arg' is of non-POD type 'CopyVariadic'"
//@ diag: 44:29 warning "second argument to 'va_arg' is of non-POD type 'Deep<CopyDefault>'"
//@ diag: 45:29 warning "second argument to 'va_arg' is of non-POD type 'AssignValue'"
//@ strict-diags
struct CopyVariadic { int i; CopyVariadic() = default; CopyVariadic(const CopyVariadic &, ...) = delete; };
struct CopyDefault { int i; CopyDefault() = default; CopyDefault(const CopyDefault &, int = 0) = delete; };
struct MoveVariadic { int i; MoveVariadic() = default; MoveVariadic(const MoveVariadic &) = default; MoveVariadic(MoveVariadic &&, ...) = delete; };
struct AssignValue { int i; AssignValue() = default; AssignValue(const AssignValue &) = default; AssignValue &operator=(AssignValue) = delete; };
template <class T> struct Member { T m; };
template <class T> struct Array { T m[2]; };
template <class T> struct Base : T {};
template <class T> struct Deep { Member<T> m; };

template <class T> constexpr bool copy_trivial = __has_trivial_copy(T) || __has_nothrow_copy(T);
static_assert(!copy_trivial<CopyVariadic> && !copy_trivial<Member<CopyVariadic>> && !copy_trivial<Array<CopyVariadic>>);
static_assert(!copy_trivial<Base<CopyVariadic>> && !copy_trivial<Deep<CopyVariadic>>);
static_assert(!copy_trivial<CopyDefault> && !copy_trivial<Member<CopyDefault>> && !copy_trivial<Array<CopyDefault>>);
static_assert(!copy_trivial<Base<CopyDefault>> && !copy_trivial<Deep<CopyDefault>>);

static_assert(!__has_trivial_move_constructor(MoveVariadic) && !__has_trivial_move_constructor(CopyVariadic));

template <class T> constexpr bool assign_trivial = __has_trivial_assign(T) || __has_nothrow_assign(T);
static_assert(!assign_trivial<AssignValue> && !assign_trivial<Member<AssignValue>> && !assign_trivial<Array<AssignValue>>);
static_assert(!assign_trivial<Base<AssignValue>> && !assign_trivial<Deep<AssignValue>>);

// Another deleted constructor is no copy member, and a deleted member with the
// implicit signature is trivial.
struct Other { int i; Other() = default; Other(int, ...) = delete; void operator=(int) = delete; };
struct Plain { int i; Plain() = default; Plain(const Plain &) = delete; Plain &operator=(const Plain &) = delete; };
static_assert(copy_trivial<Other> && assign_trivial<Other> && copy_trivial<Plain> && assign_trivial<Member<Plain>>);

void f(int n, ...) {
  __builtin_va_list l;
  __builtin_va_start(l, n);
  (void)__builtin_va_arg(l, CopyVariadic);
  (void)__builtin_va_arg(l, Deep<CopyDefault>);
  (void)__builtin_va_arg(l, AssignValue);
  (void)__builtin_va_arg(l, Other);
  (void)__builtin_va_arg(l, Plain);
  __builtin_va_end(l);
}
