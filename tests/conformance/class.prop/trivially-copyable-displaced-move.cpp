// [class.prop]/1, [special]/6: a class whose only copy or move member is
// displaced by a deleted one with stronger constraints has no eligible one, so
// neither the class nor one that holds it is trivially copyable (WP-6272). A
// class that holds it in an anonymous struct is one, as in clang (WP-6566).
//@ std: c++20
//@ skip(clang): clang counts the deleted member and the implicitly deleted ones as trivial
template <class T> concept Any = sizeof(T) > 0;
template <class T> concept More = Any<T> && alignof(T) > 0;
template <class T> struct MoveOnly { int i; MoveOnly(MoveOnly &&) requires Any<T>; MoveOnly(MoveOnly &&) requires More<T> = delete; };
template <class T> struct AssignOnly { int i; AssignOnly &operator=(AssignOnly &&) requires Any<T>; AssignOnly &operator=(AssignOnly &&) requires More<T> = delete; };
template <class T> struct Holder { T m; };
template <class T> struct ConstHolder { const T m; };
template <class T> struct Anonymous { struct { T m; }; };
template <class T> struct AnonymousUnion { union { T m; int j; }; };
template <class T> struct Derived : T {};
template <class T> constexpr bool none_but_anonymous = !__is_trivially_copyable(T) && !__is_trivially_copyable(Holder<T>) && !__is_trivially_copyable(ConstHolder<T>) &&
    __is_trivially_copyable(Anonymous<T>) && !__is_trivially_copyable(AnonymousUnion<T>) && !__is_trivially_copyable(Derived<T>);
static_assert(none_but_anonymous<MoveOnly<int>>);
static_assert(none_but_anonymous<AssignOnly<int>>);
