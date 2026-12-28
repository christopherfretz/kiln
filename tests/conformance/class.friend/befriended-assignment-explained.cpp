// [class.friend]/1, [class.prop]/1: the notes that say why a class is not
// trivially copyable name its member, not the copy assignment operator of
// another class that it befriends (WP-5993). clang 19 gives no such notes.
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang>=22
//@ diag: 14:15 error "static assertion failed due to requirement '__is_trivially_copyable(P)'"
//@ diag: 14:15 note "'P' is not trivially copyable"
//@ diag: 14:15 note "because it has a non-trivially-copyable member 'v' of type 'V'"
//@ diag: 13:8 note "'P' defined here"
struct V { V(const V&); };
struct M { M& operator=(const M&); };
struct P { friend M& M::operator=(const M&); V v; };
static_assert(__is_trivially_copyable(P));
