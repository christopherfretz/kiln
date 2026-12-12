// A builtin type trait records the classes its evaluation reads (WP-5055,
// spec/ast.md §18.14.11): its operands, both types of every implicit
// conversion it computes, the class and return type of every candidate it
// considers, the classes whose completion, bases, special members or
// definition bits it reads, and the associated classes of an ADL lookup.
// Each is linked as a completion of the holder and charges when its
// subobject walk misses, so a class no operand names (a conversion
// function's result, a converting constructor's or `operator=`'s parameter,
// a pointee of a derived-to-base conversion, an aggregate element, a
// function pointer's parameter, an ADL friend's class, a deduced
// conversion's result) charges, on a `true` answer and on a `false` one.
// The same shapes over clean classes stay complete, and so does a read
// class whose dependent evaluation (its partial specialization selection)
// is keyed: its completion links the key.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-trait-reads.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B> struct Dt {};
template <> struct Dt<false> { ~Dt() = delete; };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
// `H<long>` reads an unkeyed exception specification (`extent_miss`); its
// base and its destructor's deletedness follow it. `HC<long>` is clean.
template <class T> struct H : Pick<noexcept(W<T>()), Meta, Other>::type {
  Dt<noexcept(W<T>())> d;
};
template <class T> struct HC : Meta { T t; };

template <class F, class T> using Conv = IC<bool, __is_convertible(F, T)>;
template <class F, class T> using NtConv = IC<bool, __is_nothrow_convertible(F, T)>;
template <class T, class A> using Ctor = IC<bool, __is_constructible(T, A)>;
template <class T, class A> using Asg = IC<bool, __is_assignable(T, A)>;
template <class F, class A> using Inv = IC<bool, __is_invocable(F, A)>;
template <class T> using EqTriv = IC<bool, __is_trivially_equality_comparable(T)>;

// 1. Charged (`unaccounted=1`): the conversion function's result class `D`
//    (non-template, never in `extent_miss` itself) holds `H<long>`.
struct D : Meta { H<long> h; };
struct Src { operator D() const noexcept; };
using a1 = Conv<Src, Meta>;
using a2 = Ctor<Meta, Src>;
using a3 = NtConv<Src, Meta>;
// A converting constructor's and an `operator=`'s parameter class.
struct Src2 {};
struct P { P(Src2); H<long> h; };
struct T2 { T2(P); };
struct T4 { T4 &operator=(P); };
using a4 = Ctor<T2, Src2>;
using a5 = Asg<T4 &, Src2>;
// The pointee of a derived-to-base pointer conversion.
struct D6 : H<long> {};
struct S6 { operator D6 *() const; };
using a6 = Conv<S6, Meta *>;
// A parenthesized aggregate initialization's element.
struct Agg { Meta m; };
using a7 = Ctor<Agg, Src>;
// A function pointer's parameter and return classes.
struct R { H<long> h; };
using a8 = Inv<R (*)(P), Src2>;
// An `operator==` friend found by ADL only through a template argument's
// class, instantiated before the trait.
template <class T> struct X { int v; bool operator==(const X &) const = default; };
template <class T> struct Tag {
  friend bool operator==(const X<Tag> &,
                         const typename Pick<noexcept(W<T>()), X<Tag>, int>::type &) {
    return true;
  }
};
constexpr unsigned long tag_size = sizeof(Tag<long>);
using a9 = EqTriv<X<Tag<long>>>;
// A conversion function template deducing the result class.
struct T10 { T10(P); };
struct S10 {
  template <class T>
    requires(!__is_same(T, T10))
  operator T() const;
};
using a10 = Ctor<T10, S10>;
// A `false` answer: two conversion functions whose result classes are
// missed are ambiguous.
struct DA : Meta { H<long> h; };
struct DB : Meta { H<long> h; };
struct S11 { operator DA() const; operator DB() const; };
using a11 = Conv<S11, Meta>;

// 2. Complete (`unaccounted=0`): the same shapes over `HC<long>`, a
//    conversion to the same class, a converting constructor from a
//    pointer, a pointer to a class template specialization that is never
//    instantiated, and a read class whose partial specialization selection
//    is keyed (the completion link).
struct DC : Meta { HC<long> h; };
struct SrcC { operator DC() const noexcept; };
using c1 = Conv<SrcC, Meta>;
using c2 = Ctor<Meta, SrcC>;
using c3 = NtConv<SrcC, Meta>;
struct PC { PC(Src2); HC<long> h; };
struct T2C { T2C(PC); };
struct T4C { T4C &operator=(PC); };
using c4 = Ctor<T2C, Src2>;
using c5 = Asg<T4C &, Src2>;
struct D6C : HC<long> {};
struct S6C { operator D6C *() const; };
using c6 = Conv<S6C, Meta *>;
using c7 = Ctor<Agg, SrcC>;
struct RC { HC<long> h; };
using c8 = Inv<RC (*)(PC), Src2>;
template <class T> struct TagC {
  friend bool operator==(const X<TagC> &, const int &) { return true; }
};
constexpr unsigned long tagc_size = sizeof(TagC<long>);
using c9 = EqTriv<X<TagC<long>>>;
struct T10C { T10C(PC); };
struct S10C {
  template <class T>
    requires(!__is_same(T, T10C))
  operator T() const;
};
using c10 = Ctor<T10C, S10C>;
struct DAC : Meta { HC<long> h; };
struct DBC : Meta { HC<long> h; };
struct S11C { operator DAC() const; operator DBC() const; };
using c11 = Conv<S11C, Meta>;
using c12 = Conv<Meta, Meta>;
struct Str { Str(const char *); };
using c13 = Conv<const char *, Str>;
template <class T> struct Box { T t; };
struct Q { Q(Box<H<long>> *); };
using c14 = Ctor<Q, Box<H<long>> *>;
template <class T> struct PS { int x; };
template <class T> struct PS<T *> : Meta { int y; };
constexpr unsigned long ps_size = sizeof(PS<long *>);
struct S15 { operator PS<long *>() const; };
using c15 = Conv<S15, Meta>;

// 3. Default arguments a nothrow answer reads (G10): the nothrow walk
//    looks up the destructor of each temporary of a default argument the
//    operation uses, so the temporary's class is read. A destructor whose
//    exception specification follows `W<long>` charges; with a clean
//    `Nc<long>` and with an ordinary destructor the accounts stay complete
//    (a constructor, an inherited constructor, an `operator()` and a
//    converting constructor).
template <class T> using NtCtor = IC<bool, __is_nothrow_constructible(T, Src2)>;
template <class F, class A> using NtInv = IC<bool, __is_nothrow_invocable(F, A)>;
template <class F, class T> using NtConv2 = IC<bool, __is_nothrow_convertible(F, T)>;
struct Name { Name(const char *) noexcept; ~Name(); };
struct Logger { Logger(Src2, Name = "default") noexcept; };
using d1 = NtCtor<Logger>;
struct B1 { B1(Src2, Name = "default") noexcept; };
struct T1 : B1 { using B1::B1; };
using d2 = NtCtor<T1>;
struct F2 { void operator()(Src2, Name = "default") const noexcept; };
using d3 = NtInv<F2, Src2>;
struct DD3 { ~DD3(); };
struct T3 { T3(Src2, DD3 = DD3{}) noexcept; };
using d4 = NtConv2<Src2, T3>;
template <class T> struct Nm { Nm(const char *) noexcept; ~Nm() noexcept(noexcept(W<T>())); };
template <class T> struct Nc { Nc(const char *) noexcept; ~Nc(); };
struct LoggerM { LoggerM(Src2, const Nm<long> & = "d") noexcept; };
using d5 = NtCtor<LoggerM>;
struct LoggerC { LoggerC(Src2, const Nc<long> & = "d") noexcept; };
using d6 = NtCtor<LoggerC>;
