// [temp.friend]/9: a friend template constrained on a parameter of the
// enclosing class template stays a template of its own when the class was
// instantiated in a precompiled header and the namespace's template with
// an equal head comes after it (WP-6030).
//@ expect: run
//@ std: c++20
//@ pch: Inputs/p9-member-like-friend-own-template.h
//@ stdout: 3 2 2 2
template <S<1> T> int head(T, X) { return 2; }
template <class T> int trailing(T, X) requires S<T, 1> { return 2; }
template <Same<int> T> int type(T, X) { return 2; }
template <class T> constexpr bool ambiguous = !requires(T t) { head(t, a); } &&
    !requires(T t) { trailing(t, a); } && !requires(T t) { type(t, a); };
static_assert(ambiguous<int>);

extern "C" int printf(const char *, ...);
int main() { printf("%d %d %d %d\n", friends(), ::head(0, a), ::trailing(0, a), ::type(0, a)); }
