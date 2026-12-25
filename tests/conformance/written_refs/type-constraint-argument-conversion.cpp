// The written-reference table (spec/ast.md §18.15.1): the conversion
// function that a constant argument of a type-constraint selects has a
// token-less row at the argument, held by what a name written there is held
// by: the declaration whose template-head it is in, or the parameter that
// spells the placeholder. No row names a specialization: the argument is
// converted once, where it is written. Built-in conversions likewise. The
// requires-clause of `clause` is the comparison (WP-6030).
//@ written-refs: type-constraint-argument-conversion.refs
//@ args: --target=aarch64-unknown-linux-gnu
//@ std: c++20
template <class T, int N> concept S = sizeof(T) >= N;
template <class T, bool B> concept Flag = B;
template <class T, unsigned long N> concept Size = sizeof(T) >= N;
struct Cv {
  constexpr operator int() const { return 1; }
};
enum E { one = 1 };
constexpr int n = 1;

template <class T> requires S<T, Cv{}> int clause(T);
template <S<Cv{}> T> int head(T);
template <S<Cv{}> auto V> int value();
int abbreviated(S<Cv{}> auto x);
int unnamed(S<Cv{}> auto);

template <S<Cv{}> T> struct Class {
  template <S<Cv{}> U> void member();
};
template <class T, class U> struct Partial;
template <S<Cv{}> T> struct Partial<T, int>;
template <S<Cv{}> T> int variable = 1;
template <S<Cv{}> T> using Alias = T;
template <class T> concept Compound = requires(T t) {
  { t } -> S<Cv{}>;
};
auto lambda = []<S<Cv{}> T>(T x) {};

// Built-in conversions, and an argument that depends on a parameter.
template <S<one> T> int from_enum(T);
template <Flag<true> T> int from_bool(T);
template <Size<n> T> int from_int(T);
template <class U, S<sizeof(U)> T> int dependent(T);

int use = head(0) + from_enum(0) + from_int(0) + abbreviated(0);

// A later parameter whose type names an earlier one takes the converted
// constant: `Cv{}` is converted once.
template <int N> struct Array {};
template <class T, int N, Array<N> A> concept Later = true;
template <Later<Cv{}, Array<1>{}> T> int later(T);
