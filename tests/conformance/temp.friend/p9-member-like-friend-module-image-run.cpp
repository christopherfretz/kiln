// [temp.friend]/9: an interface that instantiated a class with a friend
// template constrained on the class's parameters is written without a
// declaration image (`-fkiln-bmi-image`): its importers replay it, so a
// namespace-scope template with an equal head stays another one, for a
// constant and for a type (spec/modules.md §11.11, WP-6030).
//@ module: mfi=Inputs/p9-member-like-friend-image.cppm
//@ unit: Inputs/p9-member-like-friend-image-impl.cpp
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
//@ expect: run
//@ std: c++20
//@ stdout: 1 2 73
import mfi;
extern "C" int printf(const char *, ...);

// Other templates than the friends, not used by an unqualified call.
template <S<1> T> int g(T, Constant<1>);
template <Same<int> T> int g(T, Type<int>);
template <class T, class A> constexpr bool ambiguous = !requires(T t, A a) { g(t, a); };
static_assert(ambiguous<int, Constant<1>> && ambiguous<int, Type<int>>);

int main() { printf("%d %d %d\n", g(0L, Constant<8>()), g(0L, Type<long>()), own()); }
