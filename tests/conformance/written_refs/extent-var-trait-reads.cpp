// A variable template specialization whose initializer is one builtin type
// trait over the template's own type parameters (`ctor_v<T, A...>` =
// `__is_constructible(T, A...)`) is read under an entity extent, which can
// record no delegation to the variable's `VarInit` key. Its reader
// evaluates the trait again under its own holder (WP-5059, spec/ast.md
// §18.14.11), so it is charged exactly what the trait's read set (WP-5055)
// charges: over clean classes the key stays complete, as with the raw
// trait; over a class whose completion read an unkeyed part (`DT<T>`
// through `H<T>`'s noexcept-dependent member) it charges, for a `true`
// answer and for a `false` one (A, B). A variable whose trait operand is
// not one of its own parameters (C: a member of a class whose base reads
// an unkeyed noexcept) is not re-evaluated and still charges. When the
// reader's own operand goes through that member (D), the variable reads
// nothing unkeyed and the reader's lookup of `type` reads `HT<T>`'s
// uncertified base choice and charges (rule L), as the raw trait does (E).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-var-trait-reads.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B> struct Dt {};
template <> struct Dt<false> { ~Dt() = delete; };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <class T> struct H : Pick<noexcept(W<T>()), Meta, Other>::type {
  Dt<noexcept(W<T>())> d;
};
template <class T> struct HC : Meta { T t; };
template <class F, class T> using Conv = IC<bool, __is_convertible(F, T)>;

template <class T, class... A> inline constexpr bool ctor_v = __is_constructible(T, A...);
template <bool B, class T = void> struct EnableIf {};
template <class T> struct EnableIf<true, T> { using type = T; };

// A. The member declaration reads the variable template form.
template <class T> struct Sel {
  operator typename Pick<ctor_v<T>, Meta, Other>::type() const;
};
template <class T> struct DT { H<T> h; };
using a1 = Conv<Sel<int>, Meta>;
using a2 = Conv<Sel<HC<long>>, Meta>;
using c1 = Conv<Sel<DT<int>>, Meta>;
using c2 = Conv<Sel<DT<long>>, Meta>;

// B. The implicit copy constructor's selection reads it in an NTTP type.
template <class T> struct Base {
  Base();
  Base(const volatile Base &) = delete;
  template <class... A, typename EnableIf<ctor_v<T, A...>, bool>::type = false>
  Base(const Base &, A &&...);
};
template <class T> struct Opt : Base<T> {};
template <class T> struct MA : Opt<T> {};
template <class T> using Copy = IC<bool, __is_constructible(T, const T &)>;
using b1 = Copy<MA<int>>;
using b2 = Copy<MA<HC<long>>>;
using d1 = Copy<MA<DT<int>>>;
using d2 = Copy<MA<DT<long>>>;
// C. The variable's own trait operand goes through a member of a class
// whose base reads an unkeyed noexcept: not a trait of its own parameters.
struct PI { using type = int; };
struct Del { Del() = delete; };
struct PD { using type = Del; };
template <class T> struct HT : Pick<noexcept(W<T>()), PI, PD>::type {};
template <class T> inline constexpr bool ctor_t_v = __is_constructible(typename HT<T>::type);
template <class T> struct SelT {
  operator typename Pick<ctor_t_v<T>, Meta, Other>::type() const;
};
using e1 = Conv<SelT<int>, Meta>;
using e2 = Conv<SelT<long>, Meta>;

// D. The reader's own operand goes through that member; E. the raw trait.
template <class T> struct SelR {
  operator typename Pick<ctor_v<typename HT<T>::type>, Meta, Other>::type() const;
};
template <class T> struct SelRaw {
  operator typename Pick<__is_constructible(typename HT<T>::type), Meta, Other>::type() const;
};
using f1 = Conv<SelR<int>, Meta>;
using f2 = Conv<SelR<long>, Meta>;
using g1 = Conv<SelRaw<int>, Meta>;
using g2 = Conv<SelRaw<long>, Meta>;
static_assert(a1::value && a2::value && c1::value && !c2::value);
static_assert(b1::value && b2::value && d1::value && !d2::value);
static_assert(e1::value && !e2::value && f1::value && !f2::value);
static_assert(g1::value && !g2::value);
