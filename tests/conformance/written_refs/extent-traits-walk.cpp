// The M2 operand walk of a builtin type trait reads every subobject class
// (WP-5033 r3, spec/ast.md §18.14.11): bases and class-typed fields of every
// class, an implicit instantiation included, so a non-template class or an
// explicit specialization whose completion read an unkeyed part charges a
// trait over a specialization built on it. Pointer and reference members are
// no subobjects. The walk is memoized per class; the answer does not depend
// on what was walked before: a clean chain past the cap charges before any
// extent miss exists, and a class walked while a subobject's completion
// extent was still open is walked again once that extent missed.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-traits-walk.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> using Empty = IC<bool, __is_empty(T)>;
template <class T> using Empty2 = IC<bool, __is_empty(T)>;

// 1. A clean chain past the cap (16) charges, a shorter one stays complete,
//    before any extent miss exists in the unit.
struct C0 { int x; };
struct C1 { C0 c; };
struct C2 { C1 c; };
struct C3 { C2 c; };
struct C4 { C3 c; };
struct C5 { C4 c; };
struct C6 { C5 c; };
struct C7 { C6 c; };
struct C8 { C7 c; };
struct C9 { C8 c; };
struct C10 { C9 c; };
struct C11 { C10 c; };
struct C12 { C11 c; };
struct C13 { C12 c; };
struct C14 { C13 c; };
struct C15 { C14 c; };
struct C16 { C15 c; };
struct C17 { C16 c; };
using k16 = Empty<C16>;
using k17 = Empty<C17>;

template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <class T> struct UnkA { IC<bool, noexcept(W<T>())> tag; };
template <class T> using Ctor0 = IC<bool, __is_constructible(T)>;
template <class T> using Sz = IC<unsigned long, sizeof(T)>;
template <class T> using TC = IC<bool, __is_trivially_copyable(T)>;
template <class T> using Triv = IC<bool, __is_trivial(T)>;
template <class T> using Asg = IC<bool, __is_assignable(T &, const T &)>;
template <class T> using Conv = IC<bool, __is_convertible(T, T)>;
template <class T> using EmptyIn = IC<bool, __is_empty(T)>;
template <class T> using EmptyInC = IC<bool, __is_empty(T)>;

// 2. Charged: implicit instantiations over a non-template class (as a base,
//    a field, a template argument's field) and over an explicit
//    specialization that read an unkeyed part; a member class of one; the
//    non-template class itself; a specialization over an unkeyed one.
struct NB { UnkA<long> u; };
template <class T> struct Box { T t; };
template <> struct Box<char> { UnkA<long> u; };
template <class T> struct D : NB {};
template <class T> struct DF { NB n; };
template <class T> struct DT { T t; };
template <class T> struct G { Box<char> b; };
template <class T> struct Out2 { struct In { NB n; }; };
template <class T> struct DU : UnkA<short> {};
using x1 = Empty<D<int>>;
using x2 = Empty<DF<int>>;
using x3 = Empty<DT<NB>>;
using x4 = Ctor0<DF<int>>;
using x5 = Empty<G<int>>;
using x6 = TC<D<int>>;
using x7 = Triv<G<int>>;
using x8 = Asg<G<int>>;
using x9 = Conv<G<int>>;
using x10 = EmptyIn<Out2<int>::In>;
using x0 = Empty<NB>;
using z1 = Sz<D<int>>;
using u1 = Empty<DU<int>>;

// 3. Complete: the same shapes over clean non-template classes and a clean
//    explicit specialization; pointer and reference members (no subobjects)
//    of an unkeyed class, and a class pointing to itself.
struct Clean { int x; };
template <> struct Box<long> { Clean c; };
template <class T> struct DC : Clean {};
template <class T> struct DFC { Clean c; };
template <class T> struct GC { Box<long> b; };
template <class T> struct Out3 { struct In { Clean c; }; };
struct PR { UnkA<long> *p; UnkA<long> &r; };
struct Node { Node *next; int v; };
using c1 = Empty<DC<int>>;
using c2 = Empty<DFC<int>>;
using c3 = Empty<DT<Clean>>;
using c4 = Ctor0<DFC<int>>;
using c5 = Empty<GC<int>>;
using c6 = TC<DC<int>>;
using c7 = Triv<GC<int>>;
using c8 = Asg<GC<int>>;
using c9 = Conv<GC<int>>;
using c10 = EmptyInC<Out3<int>::In>;
using c11 = Empty<PR>;
using c12 = Empty<Node>;
using c13 = Empty<C10>;
// A member typedef's miss is member-precise (rule M): it sets its own bit,
// which no class-property trait reads, and not its class's.
template <class T> struct UnkT { using tag = IC<bool, noexcept(W<T>())>; };
struct NT2 { UnkT<long> u; };
using c14 = Empty<NT2>;

// 4. Memo: a satisfaction check during the completion of `NM` (its
//    defaulted copy constructor's overload resolution) walks `Holder<NM>`
//    while `NM`'s declaration extent is open and has already missed (the
//    unkeyed deduction of `CT<int>(CT &)`): the check charges (WP-5055 A4),
//    unmemoized. A trait over `Holder<NM>` formed later charges, as it does
//    when nothing walked it before, and so does its reuse.
template <class T> struct Holder { T t; };
struct NM;
template <class T> struct CT {
  CT();
  CT(const CT &);
  template <class U = T, bool B = noexcept(W<U>())> CT(CT &);
  template <class V = NM>
    requires(__is_empty(Holder<V>) || true)
  CT(const CT &, int = 0);
};
struct NM {
  CT<int> c;
  NM(NM &) = default;
  NM();
};
using h1 = Empty<Holder<NM>>;
using h2 = Empty2<Holder<NM>>;
using h3 = Empty<Holder<NM>>;
using h4 = Empty<NM>;
