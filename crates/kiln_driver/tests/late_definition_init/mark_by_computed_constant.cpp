// Each variable uses a constant that the instantiation of a template computed
// from `f`, defined later. The result holds the value only: an enumerator, a
// bound, a specifier, a template argument, a width, an alignment.
constexpr int f();
#define LATE(T) __builtin_constant_p(f() + 0 * sizeof(T))
template <int N> struct Z {
  static constexpr int v = N;
};
template <bool B> struct Pick {
  using t = char;
};
template <> struct Pick<true> {
  using t = int;
};
template <class T> struct Enumerator { enum { v = LATE(T) }; };
template <class T> struct Scoped { enum class E { v = LATE(T) }; };
template <class T> struct Nested { struct I { enum { v = LATE(T) }; }; };
template <class T> struct Underlying { enum E : typename Pick<LATE(T)>::t { v = 1 }; };
template <class T> struct Bound { char a[LATE(T) ? 1 : 2]; };
template <class T> struct Typedef { typedef char a[LATE(T) ? 1 : 2]; };
template <class T> struct Static { static char a[LATE(T) ? 1 : 2]; };
template <class T> char (&returned(T))[LATE(T) ? 1 : 2];
template <class T> void specified() noexcept(LATE(T));
template <class T> struct Specified { void g() noexcept(LATE(T)); };
template <class T, int N = LATE(T)> struct Default { static constexpr int v = N; };
template <class T, int N = LATE(T)> constexpr int default_of() { return N; }
template <class T> using Alias = Z<LATE(T)>;
template <class T> using Inner = Z<LATE(T)>;
template <class T> using AliasOfAlias = Inner<T>;
template <class T> decltype(Z<LATE(T)>()) declared();
template <class T> auto deduced() { return Z<LATE(T)>(); }
template <class T> auto trailing() -> Z<LATE(T)>;
template <class T> struct Member { using t = Z<LATE(T)>; };
template <class T> struct Base : Z<LATE(T)> {};
template <class T> struct Width { unsigned b : LATE(T) ? 1 : 2; };
template <class T> struct alignas(LATE(T) ? 8 : 16) Aligned {};
template <class T> struct Explicit { explicit(LATE(T)) constexpr Explicit(int) {} };
template <class T> constexpr int local() { struct L { char a[LATE(T) ? 1 : 2]; }; return sizeof(L); }
template <class T> auto local_type() { struct L { char a[LATE(T) ? 1 : 2]; }; return L(); }
template <class T> struct X {
  static int enumerator, scoped, nested, underlying, bound, typedef_, static_, returned_, own, specified_, specified_member,
      default_, default_function, alias, alias_of_alias, declared_, deduced_, trailing_, member, base, width, aligned, explicit_, local_,
      local_type_, argument;
};
#define DEFINE(name, ...) template <class T> int X<T>::name = __VA_ARGS__
DEFINE(enumerator, Enumerator<T>::v);
DEFINE(scoped, (int)Scoped<T>::E::v);
DEFINE(nested, Nested<T>::I::v);
DEFINE(underlying, sizeof(typename Underlying<T>::E));
DEFINE(bound, sizeof(Bound<T>));
DEFINE(typedef_, sizeof(typename Typedef<T>::a));
DEFINE(static_, sizeof(Static<T>::a));
DEFINE(returned_, sizeof(returned(T())));
DEFINE(own, sizeof(char[LATE(T) ? 1 : 2]));
DEFINE(specified_, noexcept(specified<T>()));
DEFINE(specified_member, noexcept(((Specified<T> *)nullptr)->g()));
DEFINE(default_, Default<T>::v);
DEFINE(default_function, default_of<T>());
DEFINE(alias, Alias<T>::v);
DEFINE(alias_of_alias, AliasOfAlias<T>::v);
DEFINE(declared_, decltype(declared<T>())::v);
DEFINE(deduced_, decltype(deduced<T>())::v);
DEFINE(trailing_, decltype(trailing<T>())::v);
DEFINE(member, Member<T>::t::v);
DEFINE(base, Base<T>::v);
DEFINE(width, Width<T>{1}.b);
DEFINE(aligned, alignof(Aligned<T>));
DEFINE(explicit_, __is_convertible(int, Explicit<T>));
DEFINE(local_, local<T>());
DEFINE(local_type_, sizeof(local_type<T>()));
DEFINE(argument, Z<LATE(T)>::v);
using I = X<int>;
int r = I::enumerator + I::scoped + I::nested + I::underlying + I::bound + I::typedef_ + I::static_ + I::returned_ + I::own +
        I::specified_ + I::specified_member + I::default_ + I::default_function + I::alias + I::alias_of_alias + I::declared_ +
        I::deduced_ + I::trailing_ + I::member + I::base + I::width + I::aligned + I::explicit_ + I::local_ + I::local_type_ +
        I::argument;
constexpr int f() { return 7; }
int main() { return r; }
